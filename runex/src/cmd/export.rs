//! `runex export <shell> [--bin NAME]` — emit the integration script
//! the shell wrapper sources at startup.
//!
//! `validate_bin` lives here (not in `util/`) because its policy is
//! export-specific: only `--bin` ever flows through it, and the
//! "printable ASCII only" guard exists to stop Unicode homoglyphs
//! from being baked into a generated shell script.

use std::path::Path;

use crate::domain::shell::Shell;

use crate::{resolve_config, resolve_config_opt, CmdOutcome, CmdResult, MAX_BIN_LEN};

/// Validate the `--bin` argument for `export`.
///
/// Rejects values that are empty, whitespace-only, too long, contain
/// control characters, or contain non-printable-ASCII characters.
/// Only printable ASCII (plus the ASCII space) is allowed to prevent
/// Unicode homoglyphs and bidirectional overrides from being silently
/// embedded in generated shell scripts.
///
/// The ASCII space is permitted because `--bin` defaults to
/// `current_exe()` and real installs live under paths like
/// `C:\Program Files\...` or `C:\Users\John Doe\...`; every shell
/// template quotes the bin placeholder, so a space is safe to embed.
///
/// Returns the error message to surface to the user on validation
/// failure; `Ok(())` when the value passes. Caller is responsible
/// for `eprintln!`ing the message and returning
/// `CmdOutcome::ExitCode(1)` — keeping `validate_bin` itself I/O-free
/// makes it a pure function the unit tests can drive directly.
pub(crate) fn validate_bin(bin: &str) -> Result<(), String> {
    if bin.trim().is_empty() {
        return Err("--bin must not be empty or whitespace-only".into());
    }
    if bin.len() > MAX_BIN_LEN {
        return Err(format!(
            "--bin is too long ({} bytes); maximum is {MAX_BIN_LEN}",
            bin.len()
        ));
    }
    if bin.chars().any(|c| c.is_ascii_control() || c == '\u{0085}' || c == '\u{2028}' || c == '\u{2029}') {
        return Err("--bin contains an invalid control character".into());
    }
    if bin.chars().any(|c| !c.is_ascii() || (c != ' ' && !c.is_ascii_graphic())) {
        return Err("--bin must contain only printable ASCII characters".into());
    }
    Ok(())
}

/// `runex export <shell>` handler.
///
/// In the static-cache layout, `--bin` is an `Option<String>`:
///
/// * `None` (= flag omitted) → bake `current_exe()` into the
///   generated hook so per-keystroke invocations don't pay PATH
///   resolution. This is the recommended default.
/// * `Some(s)` → use `s` verbatim. `--bin runex` keeps the legacy
///   bare-name behaviour for power users hand-managing dotfiles
///   that source the same exported script across multiple
///   machines with different installations.
///
/// `docs/design.md`, "Shell integration is a static cache", gives
/// the reasons for baking `current_exe()` into the cache rather than
/// into the rc file.
pub(crate) fn handle(shell: String, bin: Option<String>, config_flag: Option<&Path>) -> CmdResult {
    // Static-cache layout: --bin is Option<String>. None means
    // "use current_exe()", which bakes an absolute path into the
    // generated script and lets per-keystroke `runex hook`
    // invocations skip the PATH lookup. On WSL with a `mise` shim
    // ahead of ~/.cargo/bin/runex, that lookup costs ~470 ms per
    // invocation (mise startup overhead through the shim wrapper).
    //
    // Some(s) embeds `s` verbatim; `--bin runex` keeps the bare name
    // for power users hand-managing dotfiles that need to source the same
    // exported script across multiple machines with different
    // installations. Most callers should leave --bin off.
    //
    // current_exe() returns the post-exec real binary even when the
    // process was launched via a `mise` shim (Linux: /proc/self/exe;
    // Windows: GetModuleFileNameW), so the baked path bypasses the
    // shim by construction.
    let effective_bin = bin.unwrap_or_else(|| crate::util::path::current_exe_or_default("runex"));
    if let Err(msg) = validate_bin(&effective_bin) {
        eprintln!("error: {msg}");
        return Ok(CmdOutcome::ExitCode(1));
    }
    let s: Shell = shell.parse().map_err(|e: crate::domain::shell::ShellParseError| {
        Box::<dyn std::error::Error>::from(e.to_string())
    })?;
    let config = if config_flag.is_some() {
        let (_path, cfg) = resolve_config(config_flag)?;
        Some(cfg)
    } else {
        let (_path, cfg, _err) = resolve_config_opt(None);
        cfg
    };

    // Prepend the integration-cache header so the same byte stream
    // serves both `runex export <shell>` (stdout) and `runex init
    // <shell>` (cache file). Doctor parses the header to
    // detect drift / version mismatch / missing baked-bin path; having
    // the same format on both write paths keeps the parser simple.
    //
    // Header is omitted for clink because clink's lua install path
    // and freshness probe already use a different format (the lua
    // file is byte-compared against export output in
    // `infra::integration_check::check_clink_lua_freshness`).
    let header = if matches!(s, Shell::Clink) {
        String::new()
    } else {
        let cp = crate::infra::integration_cache::comment_prefix_for(s);
        crate::infra::integration_cache::cache_header(cp, &effective_bin)
    };
    let body = crate::app::shell_export::export_script(s, &effective_bin, config.as_ref());
    print!("{header}{body}");
    Ok(CmdOutcome::Ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmd;

    #[test]
    fn validate_bin_rejects_empty() {
        assert!(cmd::export::validate_bin("").is_err());
        assert!(cmd::export::validate_bin("   ").is_err());
    }

    #[test]
    fn validate_bin_rejects_oversize() {
        let huge = "a".repeat(MAX_BIN_LEN + 1);
        assert!(cmd::export::validate_bin(&huge).is_err());
    }

    #[test]
    fn validate_bin_rejects_control_characters() {
        assert!(cmd::export::validate_bin("ru\nnex").is_err()); // literal newline
        assert!(cmd::export::validate_bin("ru\x07nex").is_err()); // BEL
    }

    #[test]
    fn validate_bin_rejects_non_ascii() {
        assert!(cmd::export::validate_bin("rünex").is_err());
    }

    #[test]
    fn validate_bin_accepts_normal_name() {
        assert!(cmd::export::validate_bin("runex").is_ok());
        assert!(cmd::export::validate_bin("/usr/local/bin/runex").is_ok());
    }

    /// `--bin` defaults to `current_exe()`, so a runex installed
    /// under a path containing spaces (`C:\Program Files\...`,
    /// `C:\Users\John Doe\.cargo\bin\...`) must validate. The
    /// shell templates quote the bin placeholder, so a space is
    /// safe to embed; only control characters and non-ASCII stay
    /// rejected.
    #[test]
    fn validate_bin_accepts_paths_with_spaces() {
        assert!(cmd::export::validate_bin(r"C:\Program Files\runex\runex.exe").is_ok());
        assert!(cmd::export::validate_bin(r"C:\Users\John Doe\.cargo\bin\runex.exe").is_ok());
        assert!(cmd::export::validate_bin("/home/user/my tools/runex").is_ok());
    }
}
