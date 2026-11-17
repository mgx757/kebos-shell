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
        crate::platform::make_writable(path)?;
    }
    fs::write(path, text)?;
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions)
}

impl Integration {
    /// The PowerShell script's text, for a shell that must not read the file.
    pub const POWER_SHELL: &'static str = POWER_SHELL;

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
        crate::platform::make_writable(&installed.bash).unwrap();
        fs::write(&installed.bash, "echo changed").unwrap();
        let again = Integration::install(&root).unwrap();
        assert_eq!(fs::read_to_string(&again.bash).unwrap(), bash);
        crate::platform::make_writable(&again.bash).unwrap();
        crate::platform::make_writable(&again.power_shell).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
