# Changelog

## 0.1.1 - 2027-01-01

This version fixes leftover cleanup that could delete data of other programs. Do not use the cleanup in 0.1.0.

### Fixed

- Deleting a startup entry removes only that entry. In 0.1.0 it deleted the whole `Run` key, so every program in it stopped starting with Windows.
- Shared vendor keys and folders are no longer offered as leftovers. In 0.1.0, removing a program published by Microsoft could offer the `SOFTWARE\Microsoft` key.
- Names are compared as a whole, so removing one program no longer lists programs with a similar name.
- Programs that share a registry key name in different places are listed and removed separately.
- Uninstall commands with spaces in the path are resolved to an existing program instead of being cut at the first space.
- SRI closes for an administrator restart only if the elevated start succeeded.
- Silent Uninstall works for programs that registered only a quiet command.

### Changed

- A program is shown as removed only after its Uninstall key is gone. Until then it stays in the list and cannot be scanned for leftovers.
- Every delete shows the exact paths and asks for confirmation. Deletion is still permanent.
- Every safety rule is checked again right before each delete. Protected Windows folders, other installed programs and links are refused.
- Data that another edition, a companion program or any other installed program may still use is left alone. This covers names such as "Cursor (User)", the shared `SOFTWARE\Python` key, and folders or keys that contain data of an installed program.
- A registry key with a link anywhere inside is refused, and an install folder that is a junction is not followed.
- If an uninstaller needs administrator rights, SRI offers to restart as administrator.
- Deleted and failed items are reported separately, with a reason for each failure.
- Cleanup is stricter and finds fewer items than before. Anything uncertain is left out.
- The window may load only its own files.

### Removed

- The unreleased snapshot comparison, because its name matching could list other programs.
- The PowerShell test scripts. They tested a copy of the rules, not the app. Rust tests now cover the real code.

## 0.1.0

First release. Its leftover cleanup is unsafe, see 0.1.1.
