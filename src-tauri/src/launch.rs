//! Turns registry command lines into something that can be started, and starts it.

use crate::error::{AppError, AppResult};
use crate::registry::expand_env;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;
use windows::core::{HSTRING, PCWSTR};

/// Programs that installers name without a path. They only ever mean the copy in System32.
const SYSTEM_PROGRAMS: &[&str] = &["msiexec", "rundll32"];

const PROGRAM_EXTENSIONS: &[&str] = &["exe", "com", "bat", "cmd"];

#[derive(Debug, PartialEq)]
pub enum Launch {
    Url(String),
    Program { exe: PathBuf, args: String },
}

fn is_url(command: &str) -> bool {
    !command.contains(['"', '\\'])
        && command.split_once("://").is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && !scheme.eq_ignore_ascii_case("file")
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        })
}

fn system_program(name: &str, system: &Path) -> Option<PathBuf> {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    SYSTEM_PROGRAMS
        .contains(&stem)
        .then(|| system.join(format!("{stem}.exe")))
}

fn has_program_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PROGRAM_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Finds the program in a command line without guessing: it must be an existing file.
pub fn resolve(command: &str, system: &Path, is_file: impl Fn(&Path) -> bool) -> AppResult<Launch> {
    let command = command.trim();
    if command.is_empty() {
        return Err(AppError::not_found("No uninstall command found"));
    }
    if is_url(command) {
        return Ok(Launch::Url(command.into()));
    }
    let accept = |program: &str, args: &str| {
        let program = program.trim();
        let exe = system_program(program, system).unwrap_or_else(|| PathBuf::from(program));
        (exe.is_absolute() && has_program_extension(&exe) && is_file(&exe)).then(|| {
            Launch::Program {
                exe,
                args: args.trim().into(),
            }
        })
    };
    let found = if let Some(rest) = command.strip_prefix('"') {
        rest.split_once('"')
            .and_then(|(program, args)| accept(program, args))
    } else {
        // Longest first, so that C:\Program.exe is never run for "C:\Program Files\App\un.exe".
        let ends = command.match_indices(' ').map(|(index, _)| index);
        std::iter::once(command.len())
            .chain(ends.rev())
            .find_map(|end| accept(&command[..end], &command[end..]))
    };
    found.ok_or_else(|| {
        AppError::not_found(format!("The uninstaller could not be found: {command}"))
    })
}

/// The program part of a command line, as text. Used to learn where a program lives.
pub fn program_path(command: &str) -> Option<String> {
    let command = expand_env(command);
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return rest.split_once('"').map(|(program, _)| program.into());
    }
    let end = command
        .to_ascii_lowercase()
        .find(".exe")
        .map_or(command.len(), |index| index + 4);
    Some(command[..end].into()).filter(|p: &String| !p.is_empty())
}

pub fn start(launch: &Launch) -> AppResult<()> {
    match launch {
        Launch::Url(url) => shell_execute("open", url),
        Launch::Program { exe, args } => {
            let mut command = std::process::Command::new(exe);
            if !args.is_empty() {
                command.raw_arg(args);
            }
            command.spawn()?;
            Ok(())
        }
    }
}

pub fn is_elevated() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}

pub fn restart_elevated() -> AppResult<()> {
    let exe = std::env::current_exe()?;
    shell_execute("runas", &exe.to_string_lossy())
}

fn shell_execute(verb: &str, target: &str) -> AppResult<()> {
    let result = unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from(verb),
            &HSTRING::from(target),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        )
    };
    shell_result(result.0 as isize)
}

/// ShellExecuteW reports success as a value above 32, and a declined UAC prompt as 5.
fn shell_result(code: isize) -> AppResult<()> {
    if code > 32 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    const FILES: &[&str] = &[
        r"C:\Program.exe",
        r"C:\Program",
        r"C:\Program Files\My App\unins000.exe",
        r"C:\Program Files\My App\readme.txt",
        r"C:\Tools\un.exe",
        r"C:\Tools\un.bat",
        r"C:\Windows\System32\msiexec.exe",
        r"C:\Windows\System32\rundll32.exe",
    ];

    fn run(command: &str) -> AppResult<Launch> {
        resolve(command, Path::new(r"C:\Windows\System32"), |path| {
            FILES.iter().any(|f| Path::new(f) == path)
        })
    }

    #[test]
    fn commands_resolve_to_existing_files() {
        for (command, exe, args) in [
            (
                r"C:\Program Files\My App\unins000.exe /SILENT /LOG=a b",
                r"C:\Program Files\My App\unins000.exe",
                "/SILENT /LOG=a b",
            ),
            (
                r#""C:\Program Files\My App\unins000.exe" /D="x y""#,
                r"C:\Program Files\My App\unins000.exe",
                r#"/D="x y""#,
            ),
            (
                r"C:\Program Files\My App\unins000.exe",
                r"C:\Program Files\My App\unins000.exe",
                "",
            ),
            (r"  C:\Tools\un.exe  -x ", r"C:\Tools\un.exe", "-x"),
            (r"C:\Tools\un.bat", r"C:\Tools\un.bat", ""),
            (
                "MsiExec.exe /X{0000}",
                r"C:\Windows\System32\msiexec.exe",
                "/X{0000}",
            ),
            (
                "msiexec /X{0000}",
                r"C:\Windows\System32\msiexec.exe",
                "/X{0000}",
            ),
            (
                r"RunDll32 C:\x\y.dll,Entry",
                r"C:\Windows\System32\rundll32.exe",
                r"C:\x\y.dll,Entry",
            ),
        ] {
            let expected = Launch::Program {
                exe: exe.into(),
                args: args.into(),
            };
            assert_eq!(run(command).unwrap(), expected, "{command}");
        }
    }

    #[test]
    fn anything_uncertain_is_refused() {
        for command in [
            "",
            "   ",
            r"C:\Program Files\Gone\unins000.exe /S",
            r"C:\Program Files\My App\readme.txt",
            r#""C:\Program Files\My App\unins000.exe"#,
            r#""C:\Program Files\My App\unins000.exe /S""#,
            r"un.exe /S",
            r"..\un.exe",
            "cmd /c del x",
            "powershell -c x",
            "file://server/share/un.exe",
        ] {
            assert_eq!(
                run(command).unwrap_err().code,
                ErrorCode::NotFound,
                "{command}"
            );
        }
    }

    #[test]
    fn launcher_urls_are_recognized() {
        for url in [
            "steam://uninstall/440",
            "com.epicgames.launcher://apps/x?action=uninstall",
        ] {
            assert_eq!(run(url).unwrap(), Launch::Url(url.into()));
        }
    }

    #[test]
    fn program_path_is_taken_from_the_command_text() {
        for (command, expected) in [
            (r#""C:\My App\a.exe" -min"#, Some(r"C:\My App\a.exe")),
            (r"C:\My App\a.EXE -min", Some(r"C:\My App\a.EXE")),
            (r"C:\My App\a.ico", Some(r"C:\My App\a.ico")),
            (r#""C:\My App\a.exe"#, None),
            ("", None),
        ] {
            assert_eq!(program_path(command).as_deref(), expected, "{command}");
        }
    }

    #[test]
    fn shell_results_up_to_32_are_errors() {
        assert!(shell_result(33).is_ok());
        for (code, expected) in [
            (0, ErrorCode::Other),
            (2, ErrorCode::NotFound),
            (5, ErrorCode::AccessDenied),
            (32, ErrorCode::InUse),
        ] {
            assert_eq!(shell_result(code).unwrap_err().code, expected);
        }
    }
}
