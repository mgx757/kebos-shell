//! The bundled shell integration scripts (see `integration/`). They are fixed
//! text, written to the app's data folder at start-up and marked read-only; no
//! user input or project value is ever put into them.
use crate::error::{AppError, AppResult};
use std::{
    fs,
    path::{Path, PathBuf},
};

const POWER_SHELL: &str = include_str!("integration/oluza.ps1");
const BASH: &str = include_str!("integration/oluza.bash");

/// Where the scripts were written.
#[derive(Debug)]
pub struct Integration {
    pub power_shell: PathBuf,
    pub bash: PathBuf,
}

/// The text a script file must hold. bash refuses a `\r` at the end of a line,
/// and a checkout can add one.
fn bash_text() -> String {
    BASH.replace("\r\n", "\n")
}

/// Writes `text` to `path` unless it is already there, and leaves it read-only.
fn place(path: &Path, text: &str) -> std::io::Result<()> {
    if fs::read(path).is_ok_and(|current| current == text.as_bytes()) {
        return Ok(());
    }
    if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        make_writable(path)?;
    }
    fs::write(path, text)?;
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions)
}

/// Clears the read-only attribute. `Permissions::set_readonly(false)` would do it
/// on Windows, but means "writable by everyone" elsewhere.
#[cfg(windows)]
fn make_writable(path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a NUL-terminated path that outlives the call.
    if unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// A read-only file can still be removed and written again outside Windows.
#[cfg(not(windows))]
fn make_writable(path: &Path) -> std::io::Result<()> {
    fs::remove_file(path)
}

impl Integration {
    pub fn install(folder: &Path) -> AppResult<Self> {
        let failed =
            |e: std::io::Error| AppError::io(format!("Cannot write the shell integration: {e}"));
        fs::create_dir_all(folder).map_err(failed)?;
        let integration = Self {
            power_shell: folder.join("oluza.ps1"),
            bash: folder.join("oluza.bash"),
        };
        place(&integration.power_shell, POWER_SHELL).map_err(failed)?;
        place(&integration.bash, &bash_text()).map_err(failed)?;
        Ok(integration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_written_read_only_and_rewritten_when_changed() {
        let root = std::env::temp_dir().join(format!("oluza-integration-{}", uuid::Uuid::new_v4()));
        let installed = Integration::install(&root).unwrap();
        assert_eq!(
            fs::read_to_string(&installed.power_shell).unwrap(),
            POWER_SHELL
        );
        let bash = fs::read_to_string(&installed.bash).unwrap();
        assert!(!bash.contains('\r'));
        assert!(fs::metadata(&installed.bash)
            .unwrap()
            .permissions()
            .readonly());
        // An edited copy is replaced on the next start.
        make_writable(&installed.bash).unwrap();
        fs::write(&installed.bash, "echo changed").unwrap();
        let again = Integration::install(&root).unwrap();
        assert_eq!(fs::read_to_string(&again.bash).unwrap(), bash);
        make_writable(&again.bash).unwrap();
        make_writable(&again.power_shell).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
