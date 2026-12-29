//! Filesystem-backed reads and writes for the user's config file.
//!
//! The contract is:
//!
//! - `app/config.rs` holds *parsing* and *validation* (pure, no
//!   I/O — exercised by `parse_config` / `collect_validation_issues`).
//! - This module holds every `std::fs::*` call against
//!   `~/.config/runex/config.toml` (and the `RUNEX_CONFIG` override
//!   path), wrapped behind functions that return `ConfigStoreError`
//!   so the call sites stay typed.
//!
//! The architecture test `no_filesystem_calls_in_app_layer` enforces
//! the split: any `std::fs::write` / `OpenOptions` / `rename` /
//! `remove_file` in `app/` is a regression and will fail CI.

use std::path::{Path, PathBuf};

/// Why locating, reading or writing the config file failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ConfigStoreError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot determine config directory")]
    NoConfigDir,
    #[error("config file exceeds maximum size of 10 MB")]
    FileTooLarge,
}

const MAX_CONFIG_FILE_BYTES: u64 = 10 * 1024 * 1024; // 10 MB

/// Default config file path: `$XDG_CONFIG_HOME/runex/config.toml`,
/// falling back to `~/.config/runex/config.toml` when `XDG_CONFIG_HOME`
/// is unset. All platforms use this same resolution order. Overridden
/// by the `RUNEX_CONFIG` env var.
pub(crate) fn default_config_path() -> Result<PathBuf, ConfigStoreError> {
    if let Ok(p) = std::env::var("RUNEX_CONFIG")
        && !p.is_empty() {
            return Ok(PathBuf::from(p));
        }
    let dir = crate::infra::env::xdg_config_home_with(&crate::infra::env::SystemHomeDir);
    Ok(dir.ok_or(ConfigStoreError::NoConfigDir)?.join("runex").join("config.toml"))
}

/// Read a config file into a string with the safety guarantees that
/// `app::config::load_config` relies on:
///
/// - Single fd for metadata + read (no TOCTOU between size check and
///   read).
/// - Rejects non-regular files (FIFO / device nodes) which can bypass
///   the size guard by reporting `len() == 0`.
/// - Enforces a 10 MB size cap.
///
/// On Unix, `O_NONBLOCK` prevents `open()` from blocking on a named
/// pipe with no writer.
///
/// ## Symlinks: deliberately allowed
///
/// `~/.config/runex/config.toml` is commonly a symlink into a dotfiles
/// repository (`~/dotfiles/runex/config.toml`). We canonicalise the
/// path before opening so this idiom keeps working — `O_NOFOLLOW` is
/// then applied on the *resolved* path, which means it's effectively a
/// no-op for this code path. The trade-off is documented: an attacker
/// who can already write to the user's config directory can redirect
/// this read to any file. That's a strictly weaker capability than
/// what they already have (writing arbitrary commands into the
/// abbreviation table), so we accept the risk in exchange for keeping
/// the dotfiles pattern frictionless.
pub(crate) fn read_config_source(path: &Path) -> Result<String, ConfigStoreError> {
    use std::io::Read;
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::OpenOptionsExt;
        let resolved = path.canonicalize()?;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&resolved)?
    };
    #[cfg(not(unix))]
    let mut file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(ConfigStoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "config path must be a regular file",
        )));
    }
    if meta.len() > MAX_CONFIG_FILE_BYTES {
        return Err(ConfigStoreError::FileTooLarge);
    }
    let mut content = String::new();
    file.read_to_string(&mut content)?;
    Ok(content)
}

/// Open a config file for append/write. On Unix the path is resolved
/// first and `O_NOFOLLOW` is applied to the *resolved* path, so a
/// config that is a symlink into a dotfiles repository (the idiom
/// [`read_config_source`] and [`atomically_write_config`] already
/// follow) is appended to *through* the link: the repository copy
/// grows and the link survives. Applying `O_NOFOLLOW` to the
/// unresolved path fails with `ELOOP` instead, which is what issue
/// #34 reports for `runex add` — the same symptom #29 reported for
/// `runex remove`.
///
/// When the path cannot be resolved (it does not exist yet) the given
/// path is used, so the `create(true)` behaviour for a fresh config is
/// unchanged. The symlink trade-off is the one already accepted for
/// reads and for the atomic rewrite.
#[cfg(unix)]
fn open_config_for_append_safely(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&resolved)
}

#[cfg(not(unix))]
fn open_config_for_append_safely(path: &Path) -> std::io::Result<std::fs::File> {
    // Windows has no portable O_NOFOLLOW equivalent at open() time;
    // rely on NTFS permissions at the config dir level.
    std::fs::OpenOptions::new().create(true).append(true).open(path)
}

/// Atomically replace a config file: write to a sibling temp file then
/// rename. On Unix the temp file is created with `O_NOFOLLOW` so a
/// pre-existing symlink at the temp path cannot redirect the write.
///
/// `path` is resolved to its final target first, so a config that is
/// a symlink into a dotfiles repository (the idiom
/// [`read_config_source`] deliberately follows) is edited *through*
/// the link: the repository copy changes and the link survives.
/// Renaming over the link itself would swap it for a regular file and
/// leave the repository copy untouched (issue #29). The security
/// trade-off is the one already accepted for reads. This function does
/// not validate the file; the caller (`app::config::remove_abbr_from_file`)
/// loads it as a runex config first and refuses otherwise, so a link
/// pointed at a file runex would not accept is never rewritten.
///
/// A config the caller cannot open for writing (mode 444, the Windows
/// read-only attribute) is refused before anything is written, as an
/// append to it would be; otherwise the rewritten file keeps the
/// original permission bits.
///
/// Hard links are not preserved: `rename` replaces the directory entry,
/// so the other name keeps the old content. There is no portable way to
/// detect a hard link from Rust's stable API on Windows, and dotfile
/// managers use symlinks, so this is documented rather than guarded.
fn atomically_write_config(path: &Path, contents: &str) -> Result<(), ConfigStoreError> {
    use std::io::Write;
    let path = std::fs::canonicalize(path).map_err(ConfigStoreError::Io)?;
    let path = path.as_path();
    let parent = path.parent().ok_or_else(|| {
        ConfigStoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "config path has no parent directory",
        ))
    })?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            ConfigStoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "config path has no file name",
            ))
        })?;
    let tmp = parent.join(format!(".{file_name}.runex.tmp"));

    // A rename needs only directory write access, so without this probe
    // a read-only config would be replaced where `add` is refused.
    drop(std::fs::OpenOptions::new().write(true).open(path).map_err(ConfigStoreError::Io)?);
    let original_permissions = std::fs::metadata(path).map_err(ConfigStoreError::Io)?.permissions();

    // Best-effort cleanup of a stale temp file from a previous crash.
    let _ = std::fs::remove_file(&tmp);

    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)
            .map_err(ConfigStoreError::Io)?
    };
    #[cfg(not(unix))]
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(ConfigStoreError::Io)?;

    file.write_all(contents.as_bytes()).map_err(ConfigStoreError::Io)?;
    let written = file
        .set_permissions(original_permissions)
        .and_then(|()| file.sync_all());
    drop(file);

    written.and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        ConfigStoreError::Io(e)
    })
}

/// Append a `[[abbr]]` block to `path`, preserving existing content
/// and formatting. The caller is responsible for validating the
/// `key`, `expand`, and `when_command_exists` values — the wrapper
/// `app::config::append_abbr_to_file` does that before calling here.
/// On Unix a symlink at the final path component is followed, so the
/// block lands in the link's target; a dangling link is refused (see
/// [`open_config_for_append_safely`]).
pub(crate) fn append_abbr_block(
    path: &Path,
    key: &str,
    expand: &str,
    when_command_exists: Option<&[String]>,
) -> Result<(), ConfigStoreError> {
    let mut block = String::from("\n[[abbr]]\n");
    block.push_str(&format!("key = {}\n", toml_quote(key)));
    block.push_str(&format!("expand = {}\n", toml_quote(expand)));
    if let Some(cmds) = when_command_exists {
        let quoted: Vec<String> = cmds.iter().map(|c| toml_quote(c)).collect();
        block.push_str(&format!("when_command_exists = [{}]\n", quoted.join(", ")));
    }

    use std::io::Write;
    let mut file = open_config_for_append_safely(path).map_err(ConfigStoreError::Io)?;
    file.write_all(block.as_bytes()).map_err(ConfigStoreError::Io)?;
    Ok(())
}

/// Remove all abbreviation rules with `key` from `path`. Uses
/// `toml_edit` to preserve formatting; writes atomically via a
/// sibling temp + rename. Returns the number of rules removed.
pub(crate) fn remove_abbr_block(path: &Path, key: &str) -> Result<usize, ConfigStoreError> {
    let content = read_config_source(path)?;
    let mut doc = content.parse::<toml_edit::DocumentMut>().map_err(|_| {
        ConfigStoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "failed to parse config as editable TOML",
        ))
    })?;

    let removed = if let Some(toml_edit::Item::ArrayOfTables(arr)) = doc.get_mut("abbr") {
        let before = arr.len();
        let mut i = 0;
        while i < arr.len() {
            let matches = arr
                .get(i)
                .and_then(|t| t.get("key"))
                .and_then(|v| v.as_str())
                .map(|k| k == key)
                .unwrap_or(false);
            if matches {
                arr.remove(i);
            } else {
                i += 1;
            }
        }
        before - arr.len()
    } else {
        0
    };

    if removed > 0 {
        atomically_write_config(path, &doc.to_string())?;
    }
    Ok(removed)
}

/// Quote a string value for TOML output.
fn toml_quote(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", escaped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::config::load_config;
    use serial_test::serial;

    #[test]
    fn the_reference_states_the_config_file_size_limit() {
        let reference = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("docs/config-reference.md");
        let text = std::fs::read_to_string(&reference).unwrap();
        let row = format!("| config file | {} MiB |", MAX_CONFIG_FILE_BYTES / (1024 * 1024));
        assert!(text.contains(&row), "docs/config-reference.md lacks the row: {row}");
    }

    /// Filesystem-shape tests for `load_config`. They live here
    /// because what they exercise (the size cap, the FIFO rejection,
    /// the symlink follow rules) is `read_config_source`.
    #[test]
    fn load_config_rejects_oversized_file() {
        use std::io::Write;
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(&vec![b'x'; 11 * 1024 * 1024]).unwrap();
        f.flush().unwrap();
        assert!(
            load_config(f.path()).is_err(),
            "must reject files larger than 10 MB"
        );
    }

    /// On Linux a symlink to /dev/zero reports `metadata().len() == 0`,
    /// bypassing the size guard. `read_config_source` must reject
    /// non-regular files via `is_file()`.
    #[test]
    #[cfg(unix)]
    fn load_config_rejects_symlink_to_dev_zero() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("fake_config.toml");
        std::os::unix::fs::symlink("/dev/zero", &link).unwrap();
        assert!(
            load_config(&link).is_err(),
            "load_config must reject a symlink to /dev/zero"
        );
    }

    /// A symlink pointing to a regular TOML file must be followed —
    /// the dotfiles-symlink idiom relies on it.
    #[test]
    #[cfg(unix)]
    fn load_config_follows_symlink_to_regular_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.toml");
        std::fs::write(&target, b"version = 1\n").unwrap();
        let link = dir.path().join("link_config.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let result = load_config(&link);
        assert!(
            result.is_ok(),
            "load_config must follow a symlink to a regular file: {result:?}"
        );
    }

    /// Create `link -> target` as a file symlink. Returns `None` when
    /// the platform refuses (Windows without Developer Mode or admin
    /// rights), so a test can skip rather than fail on such a runner.
    fn try_symlink_file(target: &Path, link: &Path) -> Option<()> {
        #[cfg(unix)]
        let r = std::os::unix::fs::symlink(target, link);
        #[cfg(windows)]
        let r = std::os::windows::fs::symlink_file(target, link);
        match r {
            Ok(()) => Some(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                eprintln!("skipping: cannot create symlinks here ({e})");
                None
            }
            Err(e) => panic!("symlink creation failed unexpectedly: {e}"),
        }
    }

    /// The dotfiles idiom keeps `~/.config/runex/config.toml` as a
    /// symlink into a repository. `remove` must edit the file the link
    /// points at and leave the link in place — replacing the link with
    /// a regular file leaves the repository copy untouched, which is
    /// what issue #29 reports ("remove has no effect on config.toml").
    #[test]
    fn remove_abbr_block_writes_through_symlink_and_keeps_link() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("dotfiles");
        std::fs::create_dir_all(&repo).unwrap();
        let target = repo.join("config.toml");
        std::fs::write(
            &target,
            "version = 1\n\n[[abbr]]\nkey = \"aaa\"\nexpand = \"echo a\"\n\n[[abbr]]\nkey = \"ghqm\"\nexpand = \"ghq list\"\n",
        )
        .unwrap();
        let link = dir.path().join("config.toml");
        let Some(()) = try_symlink_file(&target, &link) else { return; };

        let removed = remove_abbr_block(&link, "ghqm").expect("remove through symlink");

        assert_eq!(removed, 1);
        assert!(
            std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(),
            "the config path must still be a symlink after remove"
        );
        let repo_copy = std::fs::read_to_string(&target).unwrap();
        assert!(
            !repo_copy.contains("ghqm"),
            "the symlink target must have lost the rule: {repo_copy}"
        );
        assert!(repo_copy.contains("key = \"aaa\""), "unrelated rules must survive");
    }

    const TWO_RULES: &str = "version = 1\n\n[[abbr]]\nkey = \"aaa\"\nexpand = \"echo a\"\n\n[[abbr]]\nkey = \"ghqm\"\nexpand = \"ghq list\"\n";

    /// Given a read-only config, when `remove` runs, then it refuses
    /// like `add` does and leaves the file and its read-only flag alone.
    #[test]
    fn remove_abbr_block_refuses_read_only_config_and_leaves_it_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, TWO_RULES).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).unwrap();

        let result = remove_abbr_block(&path, "ghqm");

        let after = std::fs::read_to_string(&path).unwrap();
        let still_readonly = std::fs::metadata(&path).unwrap().permissions().readonly();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&path, perms).unwrap();
        assert!(result.is_err(), "remove must refuse a read-only config: {result:?}");
        assert_eq!(after, TWO_RULES, "the read-only config must be unchanged");
        assert!(still_readonly, "the config must stay read-only");
    }

    /// Given a config with mode 600, when `remove` rewrites it, then
    /// the rewritten file is still mode 600.
    #[cfg(unix)]
    #[test]
    fn remove_abbr_block_keeps_config_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, TWO_RULES).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

        remove_abbr_block(&path, "ghqm").expect("remove");

        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode, 0o600, "mode must survive remove, got {mode:o}");
    }

    /// Given a half-written temp file left by a crashed rewrite, when
    /// `remove` runs, then the config is rewritten whole and the temp
    /// file is gone.
    #[test]
    fn given_a_temp_file_left_by_a_crash_when_remove_runs_then_the_config_is_rewritten_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, TWO_RULES).unwrap();
        let tmp = dir.path().join(".config.toml.runex.tmp");
        std::fs::write(&tmp, "version = 1\n[[abbr]]\nkey = \"ha").unwrap();

        remove_abbr_block(&path, "ghqm").expect("remove");

        let left = std::fs::read_to_string(&path).unwrap();
        assert!(!left.contains("ghqm"), "{left}");
        assert!(left.starts_with("version = 1"), "{left}");
        assert!(!tmp.exists(), "the temp file must not stay behind");
    }

    /// Given a mode-444 config, when `remove` runs, then it refuses and
    /// the mode stays 444.
    #[cfg(unix)]
    #[test]
    fn remove_abbr_block_refuses_mode_444_config() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, TWO_RULES).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();

        let result = remove_abbr_block(&path, "ghqm");

        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
        let after = std::fs::read_to_string(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(result.is_err(), "remove must refuse a mode-444 config: {result:?}");
        assert_eq!(after, TWO_RULES);
        assert_eq!(mode, 0o444, "mode must stay 444, got {mode:o}");
    }

    /// `add` must follow the same dotfiles idiom as `remove` and the
    /// reads: append through the link into the repository copy and
    /// leave the link in place. Applying `O_NOFOLLOW` to the
    /// unresolved path fails with `ELOOP` instead (issue #34).
    #[test]
    fn append_abbr_block_writes_through_symlink_and_keeps_link() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("dotfiles");
        std::fs::create_dir_all(&repo).unwrap();
        let target = repo.join("config.toml");
        std::fs::write(
            &target,
            "version = 1

[[abbr]]
key = \"aaa\"
expand = \"echo a\"
",
        )
        .unwrap();
        let link = dir.path().join("config.toml");
        let Some(()) = try_symlink_file(&target, &link) else { return; };

        let result = append_abbr_block(&link, "foo", "bar", None);

        assert!(result.is_ok(), "append through symlink must succeed: {result:?}");
        assert!(
            std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(),
            "the config path must still be a symlink after add"
        );
        let repo_copy = std::fs::read_to_string(&target).unwrap();
        assert!(
            repo_copy.contains("key = \"foo\""),
            "the symlink target must have gained the rule: {repo_copy}"
        );
        assert!(repo_copy.contains("key = \"aaa\""), "unrelated rules must survive");
        assert!(
            std::fs::symlink_metadata(&target).unwrap().file_type().is_file(),
            "the symlink target must still be a regular file"
        );
    }

    /// A named pipe reports `metadata().len() == 0` and
    /// `read_to_string()` blocks. The non-regular file guard rejects
    /// it before any read happens.
    #[test]
    #[cfg(unix)]
    fn load_config_rejects_named_pipe() {
        use std::ffi::CString;
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("fake_config.toml");
        let path_c = CString::new(pipe.to_str().unwrap()).unwrap();
        unsafe { libc::mkfifo(path_c.as_ptr(), 0o600) };
        assert!(
            load_config(&pipe).is_err(),
            "load_config must reject a named pipe"
        );
    }

    /// Round-trip: write a config, read it back. Mostly a smoke test
    /// for `read_config_source` + `parse_config` working together
    /// across the layer boundary.
    #[test]
    fn load_config_from_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            r#"
version = 1

[[abbr]]
key = "gcm"
expand = "git commit -m"
"#,
        )
        .unwrap();

        let config = load_config(&path).unwrap();
        assert_eq!(config.version, 1);
        assert_eq!(config.abbr[0].key, "gcm");
    }

    /// Safety: env mutation is serialized via `#[serial]`. Inherited
    /// from the original `app::config` test — the contract being
    /// pinned (RUNEX_CONFIG overrides the XDG path) is unchanged.
    #[test]
    #[serial]
    fn default_config_path_env_override() {
        unsafe { std::env::remove_var("XDG_CONFIG_HOME") };
        unsafe { std::env::set_var("RUNEX_CONFIG", "/tmp/custom.toml") };
        let path = default_config_path().unwrap();
        unsafe { std::env::remove_var("RUNEX_CONFIG") };
        assert_eq!(path, PathBuf::from("/tmp/custom.toml"));
    }

    /// Safety: see `default_config_path_env_override`.
    #[test]
    #[serial]
    fn default_config_path_uses_xdg_config_home() {
        unsafe { std::env::remove_var("RUNEX_CONFIG") };
        unsafe { std::env::set_var("XDG_CONFIG_HOME", "/tmp/xdg-runex-test") };
        let path = default_config_path().unwrap();
        unsafe { std::env::remove_var("XDG_CONFIG_HOME") };
        assert_eq!(
            path,
            PathBuf::from("/tmp/xdg-runex-test/runex/config.toml")
        );
    }

    /// Safety: see `default_config_path_env_override`.
    #[test]
    #[serial]
    fn default_config_path_ignores_empty_runex_config() {
        unsafe { std::env::set_var("RUNEX_CONFIG", "") };
        unsafe { std::env::set_var("XDG_CONFIG_HOME", "/tmp/xdg-empty-test") };
        let path = default_config_path().unwrap();
        unsafe { std::env::remove_var("RUNEX_CONFIG") };
        unsafe { std::env::remove_var("XDG_CONFIG_HOME") };
        assert_eq!(
            path,
            PathBuf::from("/tmp/xdg-empty-test/runex/config.toml"),
            "empty RUNEX_CONFIG must fall through to XDG resolution"
        );
    }

    /// Safety: see `default_config_path_env_override`.
    #[test]
    #[serial]
    fn xdg_config_home_with_system_resolver_uses_env_var() {
        unsafe { std::env::set_var("XDG_CONFIG_HOME", "/tmp/xdg-test") };
        let dir = crate::infra::env::xdg_config_home_with(&crate::infra::env::SystemHomeDir).unwrap();
        unsafe { std::env::remove_var("XDG_CONFIG_HOME") };
        assert_eq!(dir, PathBuf::from("/tmp/xdg-test"));
    }

    /// Safety: see `default_config_path_env_override`.
    #[test]
    #[serial]
    fn xdg_config_home_with_system_resolver_empty_env_falls_back() {
        unsafe { std::env::set_var("XDG_CONFIG_HOME", "") };
        let dir = crate::infra::env::xdg_config_home_with(&crate::infra::env::SystemHomeDir).unwrap();
        unsafe { std::env::remove_var("XDG_CONFIG_HOME") };
        assert!(
            dir.ends_with(".config"),
            "expected ~/.config fallback, got {dir:?}"
        );
    }
}
