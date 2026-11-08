//! Finding the shells installed on this machine. Nothing here starts a process:
//! WSL distributions come from the registry, so detection never boots one.
use crate::models::Shell;
use parking_lot::RwLock;
use serde::Serialize;
use std::{
    cmp::Reverse,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// What the machine looks like. Injected so detection can be tested.
pub trait Probe: Send + Sync {
    fn env(&self, name: &str) -> Option<OsString>;
    /// `Program Files` from HKLM, which an unelevated user cannot change.
    fn machine_program_files(&self) -> Option<PathBuf>;
    fn is_file(&self, path: &Path) -> bool;
    fn subfolders(&self, path: &Path) -> Vec<PathBuf>;
    /// `HKLM\SOFTWARE\GitForWindows\InstallPath`.
    fn git_install_path(&self) -> Option<PathBuf>;
    /// `DistributionName` of each key under `HKCU\...\Lxss`.
    fn wsl_distributions(&self) -> Vec<String>;
}

/// One row of the shell list the UI shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellEntry {
    pub id: Shell,
    pub label: String,
    pub available: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detected {
    pwsh: Option<PathBuf>,
    git_bash: Option<PathBuf>,
    wsl: Vec<String>,
}

/// Newest first: numbered folders by version, then anything else (`7-preview`).
fn version_key(folder: &Path) -> Reverse<(bool, Vec<u32>)> {
    let name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parts: Option<Vec<u32>> = name.split('.').map(|p| p.parse().ok()).collect();
    Reverse((parts.is_some(), parts.unwrap_or_default()))
}

fn find_pwsh(probe: &dyn Probe, trusted_only: bool) -> Option<PathBuf> {
    let program_files = if trusted_only {
        probe.machine_program_files()
    } else {
        probe.env("ProgramFiles").map(PathBuf::from)
    };
    let mut folders = program_files
        .map(|root| probe.subfolders(&root.join("PowerShell")))
        .unwrap_or_default();
    folders.sort_by_key(|folder| version_key(folder));
    let installed = folders
        .into_iter()
        .map(|folder| folder.join("pwsh.exe"))
        .find(|path| probe.is_file(path));
    if installed.is_some() || trusted_only {
        return installed;
    }
    let path = probe.env("PATH")?;
    std::env::split_paths(&path)
        .map(|folder| folder.join("pwsh.exe"))
        .find(|candidate| candidate.is_absolute() && probe.is_file(candidate))
}

impl Detected {
    /// `trusted_only` is for the elevated host: its environment comes from the
    /// unelevated user, so `PATH` and `%ProgramFiles%` can't choose what runs
    /// elevated. Only locations under HKLM are used.
    pub fn scan(probe: &dyn Probe, trusted_only: bool) -> Self {
        let git_bash = probe
            .git_install_path()
            .map(|root| root.join(r"bin\bash.exe"))
            .filter(|path| probe.is_file(path));
        let mut wsl: Vec<String> = probe
            .wsl_distributions()
            .into_iter()
            .filter(|name| Shell::valid_distribution(name))
            .collect();
        wsl.sort_by_key(|name| name.to_lowercase());
        wsl.dedup();
        Self {
            pwsh: find_pwsh(probe, trusted_only),
            git_bash,
            wsl,
        }
    }

    pub fn entries(&self) -> Vec<ShellEntry> {
        let mut shells = vec![
            (Shell::Powershell, true),
            (Shell::Cmd, true),
            (Shell::Pwsh, self.pwsh.is_some()),
            (Shell::GitBash, self.git_bash.is_some()),
        ];
        shells.extend(self.wsl.iter().map(|n| (Shell::Wsl(n.clone()), true)));
        shells
            .into_iter()
            .map(|(id, available)| ShellEntry {
                label: id.label(),
                id,
                available,
            })
            .collect()
    }

    /// The program of a shell that needs detecting, or `None` when it is missing.
    /// PowerShell and cmd.exe are part of Windows and are found by the engine.
    pub fn program(&self, shell: &Shell) -> Option<Option<PathBuf>> {
        match shell {
            Shell::Powershell | Shell::Cmd => Some(None),
            Shell::Pwsh => self.pwsh.clone().map(Some),
            Shell::GitBash => self.git_bash.clone().map(Some),
            Shell::Wsl(name) => self.wsl.contains(name).then_some(None),
            // `ssh.exe` is found when the command is built, per session.
            Shell::Ssh(_) => Some(None),
        }
    }
}

/// The latest scan. Sessions can start before the first background scan is done,
/// in which case the first lookup scans.
pub struct ShellTable {
    probe: Box<dyn Probe>,
    trusted_only: bool,
    latest: RwLock<Option<Detected>>,
}

impl ShellTable {
    pub fn new(probe: Box<dyn Probe>, trusted_only: bool) -> Self {
        Self {
            probe,
            trusted_only,
            latest: RwLock::new(None),
        }
    }

    pub fn system(trusted_only: bool) -> Self {
        #[cfg(windows)]
        let probe = Box::new(windows::SystemProbe);
        #[cfg(not(windows))]
        let probe = Box::new(NoShells);
        Self::new(probe, trusted_only)
    }

    pub fn refresh(&self) -> Vec<ShellEntry> {
        let detected = Detected::scan(self.probe.as_ref(), self.trusted_only);
        let entries = detected.entries();
        tracing::info!(
            shells = entries.iter().filter(|e| e.available).count(),
            "shells detected"
        );
        *self.latest.write() = Some(detected);
        entries
    }

    pub fn current(&self) -> Detected {
        if let Some(detected) = self.latest.read().as_ref() {
            return detected.clone();
        }
        self.refresh();
        self.latest.read().clone().unwrap_or_default()
    }

    /// The last scan's list, without waiting for one: before the first scan only
    /// the two shells that are always there. The UI gets the rest in an event.
    pub fn entries(&self) -> Vec<ShellEntry> {
        self.latest
            .read()
            .as_ref()
            .cloned()
            .unwrap_or_default()
            .entries()
            .into_iter()
            .filter(|e| self.latest.read().is_some() || e.available)
            .collect()
    }
}

#[cfg(not(windows))]
struct NoShells;

#[cfg(not(windows))]
impl Probe for NoShells {
    fn env(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }
    fn machine_program_files(&self) -> Option<PathBuf> {
        None
    }
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }
    fn subfolders(&self, _: &Path) -> Vec<PathBuf> {
        vec![]
    }
    fn git_install_path(&self) -> Option<PathBuf> {
        None
    }
    fn wsl_distributions(&self) -> Vec<String> {
        vec![]
    }
}

#[cfg(windows)]
mod windows {
    use super::Probe;
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::{Path, PathBuf},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
        System::Registry::{
            RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
            HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_READ, RRF_RT_REG_SZ,
        },
    };

    pub struct SystemProbe;

    fn wide(value: &str) -> Vec<u16> {
        std::ffi::OsStr::new(value)
            .encode_wide()
            .chain(Some(0))
            .collect()
    }

    /// A string value, read with the type check and termination of `RegGetValueW`.
    fn string_value(root: HKEY, key: &str, value: &str) -> Option<OsString> {
        let (key, value) = (wide(key), wide(value));
        let mut buffer = vec![0u16; 1024];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: `key` and `value` are NUL-terminated; `buffer` is writable for
        // `bytes` bytes; the type out-pointer may be null.
        let status = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let length = (bytes as usize / 2).min(buffer.len());
        let text = &buffer[..length];
        let end = text.iter().position(|&c| c == 0).unwrap_or(length);
        Some(OsString::from_wide(&text[..end]))
    }

    /// The names of the keys directly under `key`.
    fn subkeys(root: HKEY, key: &str) -> Vec<String> {
        let key = wide(key);
        let mut opened: HKEY = null_mut();
        // SAFETY: `key` is NUL-terminated and the out-pointer is writable.
        let status = unsafe {
            RegOpenKeyExW(
                root,
                key.as_ptr(),
                0,
                KEY_READ | KEY_ENUMERATE_SUB_KEYS,
                &mut opened,
            )
        };
        if status != ERROR_SUCCESS {
            return vec![];
        }
        let mut names = Vec::new();
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            // SAFETY: `opened` is an open key; `name` is writable for `length`
            // characters; every optional out-pointer is null.
            let status = unsafe {
                RegEnumKeyExW(
                    opened,
                    index,
                    name.as_mut_ptr(),
                    &mut length,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if status == ERROR_NO_MORE_ITEMS || status != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        // SAFETY: opened above and closed once, here.
        unsafe { RegCloseKey(opened) };
        names
    }

    const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

    impl Probe for SystemProbe {
        fn env(&self, name: &str) -> Option<OsString> {
            std::env::var_os(name)
        }

        fn machine_program_files(&self) -> Option<PathBuf> {
            string_value(
                HKEY_LOCAL_MACHINE,
                r"SOFTWARE\Microsoft\Windows\CurrentVersion",
                "ProgramFilesDir",
            )
            .map(PathBuf::from)
        }

        fn is_file(&self, path: &Path) -> bool {
            path.is_file()
        }

        fn subfolders(&self, path: &Path) -> Vec<PathBuf> {
            std::fs::read_dir(path)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|path| path.is_dir())
                        .collect()
                })
                .unwrap_or_default()
        }

        fn git_install_path(&self) -> Option<PathBuf> {
            string_value(HKEY_LOCAL_MACHINE, r"SOFTWARE\GitForWindows", "InstallPath")
                .map(PathBuf::from)
        }

        fn wsl_distributions(&self) -> Vec<String> {
            subkeys(HKEY_CURRENT_USER, LXSS)
                .into_iter()
                .filter_map(|key| {
                    string_value(
                        HKEY_CURRENT_USER,
                        &format!(r"{LXSS}\{key}"),
                        "DistributionName",
                    )
                })
                .map(|name| name.to_string_lossy().into_owned())
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct FakeMachine {
        env: HashMap<&'static str, &'static str>,
        machine_program_files: Option<&'static str>,
        files: Vec<&'static str>,
        folders: Vec<&'static str>,
        git: Option<&'static str>,
        wsl: Vec<&'static str>,
    }

    impl Probe for FakeMachine {
        fn env(&self, name: &str) -> Option<OsString> {
            self.env.get(name).map(OsString::from)
        }
        fn machine_program_files(&self) -> Option<PathBuf> {
            self.machine_program_files.map(PathBuf::from)
        }
        fn is_file(&self, path: &Path) -> bool {
            self.files.iter().any(|f| Path::new(f) == path)
        }
        fn subfolders(&self, path: &Path) -> Vec<PathBuf> {
            self.folders
                .iter()
                .map(PathBuf::from)
                .filter(|f| f.parent() == Some(path))
                .collect()
        }
        fn git_install_path(&self) -> Option<PathBuf> {
            self.git.map(PathBuf::from)
        }
        fn wsl_distributions(&self) -> Vec<String> {
            self.wsl.iter().map(|n| n.to_string()).collect()
        }
    }

    fn available(detected: &Detected) -> Vec<String> {
        detected
            .entries()
            .into_iter()
            .filter(|e| e.available)
            .map(|e| e.id.id())
            .collect()
    }

    #[test]
    fn a_bare_machine_has_the_two_builtin_shells_and_shows_the_rest_as_missing() {
        let detected = Detected::scan(&FakeMachine::default(), false);
        assert_eq!(available(&detected), ["powershell", "cmd"]);
        let entries = detected.entries();
        assert_eq!(
            serde_json::to_value(&entries[2]).unwrap(),
            serde_json::json!({ "id": "pwsh", "label": "PowerShell 7", "available": false })
        );
        assert_eq!(entries[3].id, Shell::GitBash);
        assert!(!entries[3].available);
        assert_eq!(detected.program(&Shell::Pwsh), None);
        assert_eq!(detected.program(&Shell::Wsl("Ubuntu".into())), None);
        assert_eq!(detected.program(&Shell::Cmd), Some(None));
    }

    #[test]
    fn pwsh_prefers_the_newest_program_files_folder_then_path() {
        let machine = FakeMachine {
            env: [("ProgramFiles", r"C:\PF"), ("PATH", r"C:\tools")].into(),
            folders: vec![
                r"C:\PF\PowerShell\6",
                r"C:\PF\PowerShell\7-preview",
                r"C:\PF\PowerShell\7",
                r"C:\PF\PowerShell\10",
            ],
            files: vec![
                r"C:\PF\PowerShell\6\pwsh.exe",
                r"C:\PF\PowerShell\7-preview\pwsh.exe",
                r"C:\PF\PowerShell\7\pwsh.exe",
                r"C:\tools\pwsh.exe",
            ],
            ..FakeMachine::default()
        };
        // The "10" folder has no pwsh.exe.
        assert_eq!(
            Detected::scan(&machine, false).program(&Shell::Pwsh),
            Some(Some(PathBuf::from(r"C:\PF\PowerShell\7\pwsh.exe")))
        );
        let on_path = FakeMachine {
            env: [("ProgramFiles", r"C:\PF"), ("PATH", r"relative;C:\tools")].into(),
            files: vec![r"C:\tools\pwsh.exe", r"relative\pwsh.exe"],
            ..FakeMachine::default()
        };
        assert_eq!(
            Detected::scan(&on_path, false).program(&Shell::Pwsh),
            Some(Some(PathBuf::from(r"C:\tools\pwsh.exe")))
        );
    }

    /// What the unelevated user controls must never pick an elevated program.
    #[test]
    fn the_elevated_host_ignores_path_and_the_inherited_program_files() {
        let machine = FakeMachine {
            env: [
                ("ProgramFiles", r"C:\Users\me\fake"),
                ("PATH", r"C:\Users\me\bin"),
            ]
            .into(),
            machine_program_files: Some(r"C:\Program Files"),
            folders: vec![r"C:\Users\me\fake\PowerShell\7"],
            files: vec![
                r"C:\Users\me\bin\pwsh.exe",
                r"C:\Users\me\fake\PowerShell\7\pwsh.exe",
            ],
            ..FakeMachine::default()
        };
        assert_eq!(Detected::scan(&machine, true).program(&Shell::Pwsh), None);
        let installed = FakeMachine {
            folders: vec![r"C:\Program Files\PowerShell\7"],
            files: vec![r"C:\Program Files\PowerShell\7\pwsh.exe"],
            machine_program_files: Some(r"C:\Program Files"),
            ..FakeMachine::default()
        };
        assert_eq!(
            Detected::scan(&installed, true).program(&Shell::Pwsh),
            Some(Some(PathBuf::from(
                r"C:\Program Files\PowerShell\7\pwsh.exe"
            )))
        );
    }

    #[test]
    fn git_bash_comes_from_the_install_path_and_must_exist() {
        let mut machine = FakeMachine {
            git: Some(r"D:\Git"),
            ..FakeMachine::default()
        };
        assert_eq!(
            Detected::scan(&machine, false).program(&Shell::GitBash),
            None
        );
        machine.files = vec![r"D:\Git\bin\bash.exe"];
        assert_eq!(
            Detected::scan(&machine, false).program(&Shell::GitBash),
            Some(Some(PathBuf::from(r"D:\Git\bin\bash.exe")))
        );
    }

    #[test]
    fn wsl_distributions_are_listed_by_id_and_unsafe_names_are_dropped() {
        let machine = FakeMachine {
            wsl: vec![
                "Ubuntu",
                "podman-machine-default",
                "bad name",
                "x;rm",
                "Debian",
            ],
            ..FakeMachine::default()
        };
        let detected = Detected::scan(&machine, false);
        assert_eq!(
            available(&detected),
            [
                "powershell",
                "cmd",
                "wsl:Debian",
                "wsl:podman-machine-default",
                "wsl:Ubuntu"
            ]
        );
        assert_eq!(detected.program(&Shell::Wsl("Ubuntu".into())), Some(None));
        assert_eq!(detected.program(&Shell::Wsl("Gone".into())), None);
    }

    #[test]
    fn before_the_first_scan_only_the_builtin_shells_are_listed() {
        let table = ShellTable::new(
            Box::new(FakeMachine {
                wsl: vec!["Ubuntu"],
                ..FakeMachine::default()
            }),
            false,
        );
        let ids = |entries: Vec<ShellEntry>| -> Vec<String> {
            entries.into_iter().map(|e| e.id.id()).collect()
        };
        assert_eq!(ids(table.entries()), ["powershell", "cmd"]);
        table.refresh();
        assert_eq!(
            ids(table.entries()),
            ["powershell", "cmd", "pwsh", "git-bash", "wsl:Ubuntu"]
        );
    }
}
