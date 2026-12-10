//! Shell detection and `--shell` flag resolution.
//!
//! Two functions, layered: `resolve_shell` is what the handlers
//! call; it forwards an explicit `--shell` value to `Shell::parse`
//! and falls back to `detect_shell` when the flag is absent.

use crate::domain::shell::Shell;

/// Infer the current shell from environment variables.
///
/// Reads `$SHELL`, which Git Bash also sets for Windows programs (as a
/// path ending in `bash.exe`). Otherwise the presence of `PSModulePath`
/// indicates a PowerShell parent process.
pub(crate) fn detect_shell() -> Option<Shell> {
    shell_from_env(
        std::env::var("SHELL").ok().as_deref(),
        std::env::var("PSModulePath").is_ok(),
    )
}

/// The shell named by the `$SHELL` value `shell_var`, else pwsh when
/// `PSModulePath` is set, else none.
fn shell_from_env(shell_var: Option<&str>, ps_module_path_set: bool) -> Option<Shell> {
    if let Some(sh) = shell_var {
        // Split on both separators: Git Bash passes a Windows path,
        // and the decision must not depend on the host's path rules.
        let base = sh
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("");
        let base = match base.len().checked_sub(4) {
            Some(cut) if base.get(cut..).is_some_and(|ext| ext.eq_ignore_ascii_case(".exe")) => &base[..cut],
            _ => base,
        };
        if let Ok(s) = base.parse::<Shell>() {
            return Some(s);
        }
    }
    if ps_module_path_set {
        return Some(Shell::Pwsh);
    }
    None
}

/// Resolve shell from optional `--shell` flag, falling back to [`detect_shell`].
///
/// Returns `None` when no shell could be determined (both flag absent and detection failed).
pub(crate) fn resolve_shell(shell_flag: Option<&str>) -> Result<Option<Shell>, Box<dyn std::error::Error>> {
    if let Some(s) = shell_flag {
        let sh = s.parse::<Shell>().map_err(|e: crate::domain::shell::ShellParseError| {
            Box::<dyn std::error::Error>::from(e.to_string())
        })?;
        return Ok(Some(sh));
    }
    Ok(detect_shell())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_var_names_the_shell() {
        assert_eq!(shell_from_env(Some("/bin/zsh"), false), Some(Shell::Zsh));
        assert_eq!(shell_from_env(Some("/usr/bin/bash"), true), Some(Shell::Bash));
    }

    /// Git Bash hands a native Windows process `$SHELL` as a Windows
    /// path ending in `bash.exe`.
    #[test]
    fn shell_var_names_the_shell_with_an_exe_suffix() {
        assert_eq!(
            shell_from_env(Some(r"C:\Program Files\Git\usr\bin\bash.exe"), true),
            Some(Shell::Bash)
        );
        assert_eq!(shell_from_env(Some("C:/msys64/usr/bin/ZSH.EXE"), true), Some(Shell::Zsh));
    }

    /// `Path::file_name`, which read the name before, skipped a
    /// trailing separator.
    #[test]
    fn shell_var_with_a_trailing_separator_still_names_the_shell() {
        assert_eq!(shell_from_env(Some("/bin/bash/"), true), Some(Shell::Bash));
    }

    /// The four bytes before the end can start inside a character.
    #[test]
    fn shell_var_with_a_multibyte_name_names_no_shell() {
        assert_eq!(shell_from_env(Some("/bin/xあbc"), false), None);
        assert_eq!(shell_from_env(Some("/bin/バ.exe"), false), None);
    }

    #[test]
    fn ps_module_path_means_pwsh_when_shell_var_names_no_shell() {
        assert_eq!(shell_from_env(None, true), Some(Shell::Pwsh));
        assert_eq!(shell_from_env(Some("/bin/fish"), true), Some(Shell::Pwsh));
    }

    #[test]
    fn nothing_detected_without_either_variable() {
        assert_eq!(shell_from_env(None, false), None);
        assert_eq!(shell_from_env(Some("/bin/fish"), false), None);
    }
}
