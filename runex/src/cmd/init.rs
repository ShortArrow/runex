//! `runex init [shell] [--yes]` — seed the config file (idempotent)
//! and append the integration line to the user's shell rcfile (or
//! write the clink lua, for cmd.exe).
//!
//! The two integration installers live here because every safety
//! property (`OpenOptions::append`, `O_NOFOLLOW`, the symlink reject
//! on the clink path, the sibling-temp + rename atomic write, the
//! per-write user confirmation) is init-specific. None of it makes
//! sense in `util/` — and putting it there would mean other commands
//! could accidentally inherit the policy.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::app::init as runex_init;
use crate::domain::sanitize::sanitize_for_display;
use crate::domain::shell::Shell;
use crate::infra::env::HomeDirResolver;

use crate::resolve_config_opt;
use crate::util::prompt::{prompt_confirm, read_rc_content};
use crate::util::shell::detect_shell;
use crate::{CmdOutcome, CmdResult};

pub(crate) fn handle(
    config_path: PathBuf,
    shell_override: Option<&str>,
    yes: bool,
    env: &dyn HomeDirResolver,
) -> CmdResult {
    // Reject an unknown shell name before any prompt or write.
    let shell = if let Some(s) = shell_override {
        s.parse::<Shell>().map_err(|e: crate::domain::shell::ShellParseError| {
            Box::<dyn std::error::Error>::from(e.to_string())
        })?
    } else {
        detect_shell().unwrap_or_else(|| {
            eprintln!(
                "Could not detect shell. Defaulting to bash. \
                 Use `runex init <shell>` (e.g. `runex init pwsh`) to target a specific shell."
            );
            Shell::Bash
        })
    };

    let msg = format!("Create config at {}?", sanitize_for_display(&config_path.display().to_string()));
    if yes || prompt_confirm(&msg) {
        if let Some(parent) = config_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&config_path)
        {
            Ok(mut f) => {
                f.write_all(runex_init::default_config_content().as_bytes())?;
                println!("Created: {}", sanitize_for_display(&config_path.display().to_string()));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                println!("Config already exists: {}", sanitize_for_display(&config_path.display().to_string()));
            }
            Err(e) => return Err(e.into()),
        }
    } else {
        println!("Skipped config creation.");
    }


    let integration = match shell {
        Shell::Clink => install_clink_lua(yes, &config_path, env)?,
        _ => install_rcfile_integration(shell, &config_path, yes, env)?,
    };

    println!();
    match integration {
        Integration::Installed(rc_path) => {
            println!("{}", runex_init::next_steps_message(shell, rc_path.as_deref()))
        }
        Integration::Declined => println!("{}", runex_init::declined_integration_message(shell)),
    }
    Ok(CmdOutcome::Ok)
}

/// What the integration step left behind, for the closing blurb.
enum Integration {
    /// Installed, refreshed or already present; carries the rcfile path
    /// for the reload hint (`None` when there is no rcfile).
    Installed(Option<PathBuf>),
    /// The user answered no to the only prompt that would install it.
    Declined,
}

/// Outcome of a declined rcfile prompt: a declined refresh leaves the
/// integration that the rcfile already sources in place.
fn declined_rcfile_prompt(marker_present: bool, rc_path: PathBuf) -> Integration {
    if marker_present {
        Integration::Installed(Some(rc_path))
    } else {
        Integration::Declined
    }
}

/// Shell integration installer for bash/zsh/pwsh/nu.
///
/// Two-phase install:
///
/// 1. **Write the static cache file** at
///    `<XDG_CACHE_HOME>/runex/integration.<ext>`. The cache file
///    contains the absolute `current_exe()` path baked into the hook
///    function so per-keystroke invocations (`bind -x` etc.) skip
///    PATH lookup entirely. Atomic write via sibling-temp + rename
///    in `infra::integration_cache::write_cache_file`.
///
/// 2. **Append a source line** to the user's rcfile pointing at the
///    cache. Idempotent via `RUNEX_INIT_MARKER`; the rcfile write
///    is append-only, opens with `O_NOFOLLOW` and asks the user to
///    confirm.
///
/// Returns the rcfile path for the Next-steps blurb. Cache write
/// happens unconditionally on `--yes` or after user confirmation
/// (the rcfile prompt covers both writes since they're
/// inseparable in the install flow).
fn install_rcfile_integration(
    shell: Shell,
    config_path: &Path,
    yes: bool,
    env: &dyn HomeDirResolver,
) -> Result<Integration, Box<dyn std::error::Error>> {
    let Some(rc_path) = crate::infra::env::rc_file_for(shell, env) else {
        println!(
            "Shell integration for {:?} must be added manually. \
             Run `runex export {:?}` for the script.",
            shell, shell
        );
        return Ok(Integration::Installed(None));
    };

    // Resolve the cache file location for this shell. clink lands
    // here too via the outer `match`, but `cache_path` returns
    // `Ok(None)` for clink — we only reach this function for
    // bash/zsh/pwsh/nu, so unwrap is safe.
    let cache_path = crate::infra::integration_cache::cache_path(shell, env)?
        .expect("cache_path must return Some for non-clink shells");
    let cache_str = cache_path
        .to_str()
        .ok_or_else(|| {
            Box::<dyn std::error::Error>::from(format!(
                "cache path is not valid UTF-8: {}",
                sanitize_for_display(&cache_path.display().to_string())
            ))
        })?
        .to_string();

    let existing = read_rc_content(&rc_path);
    let marker_present = existing.contains(crate::infra::integration_check::RUNEX_INIT_MARKER);

    let msg = if marker_present {
        format!(
            "Refresh shell integration cache at {}?",
            sanitize_for_display(&cache_path.display().to_string())
        )
    } else {
        format!(
            "Install shell integration (cache at {}, source line in {})?",
            sanitize_for_display(&cache_path.display().to_string()),
            sanitize_for_display(&rc_path.display().to_string())
        )
    };
    if !(yes || prompt_confirm(&msg)) {
        println!("Skipped shell integration.");
        return Ok(declined_rcfile_prompt(marker_present, rc_path));
    }

    // Write the cache file (idempotent: atomic replace, regenerates
    // even if marker is present so re-running picks up new templates
    // / config / runex binary location).
    // Generate the cache from the same config file `handle` seeded
    // (honours `--config`); mirrors `refresh_existing_caches`. The
    // baked hook still resolves its config at runtime via
    // `RUNEX_CONFIG` / the default path — `--config` at init time
    // shapes the static parts (trigger keybinds, bake dispatcher
    // table) only.
    let bin = crate::util::path::current_exe_or_default("runex");
    let (_path, config, _err) = resolve_config_opt(Some(config_path));
    let comment_prefix = crate::infra::integration_cache::comment_prefix_for(shell);
    let header = crate::infra::integration_cache::cache_header(comment_prefix, &bin);
    let body = crate::app::shell_export::export_script(shell, &bin, config.as_ref());
    let cache_contents = format!("{header}{body}");
    crate::infra::integration_cache::write_cache_file(&cache_path, &cache_contents)?;
    println!(
        "Wrote integration cache to {}",
        sanitize_for_display(&cache_path.display().to_string())
    );

    // Append the source line to the rcfile (skipped if marker
    // already present — the cache refresh above is enough).
    if !marker_present {
        let line = crate::domain::integration::integration_line(shell, &cache_str);
        let block = format!("\n{}\n{}\n", crate::infra::integration_check::RUNEX_INIT_MARKER, line);
        if let Some(parent) = rc_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut open_opts = std::fs::OpenOptions::new();
        open_opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open_opts.custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = open_opts.open(&rc_path)?;
        file.write_all(block.as_bytes())?;
        println!("Appended source line to {}", sanitize_for_display(&rc_path.display().to_string()));
    } else {
        println!(
            "Source line already present in {}",
            sanitize_for_display(&rc_path.display().to_string())
        );
    }

    Ok(Integration::Installed(Some(rc_path)))
}

/// Write the clink lua integration to the resolved install path.
///
/// Unlike the rcfile flow, clink's lua file is a *static copy* of the
/// `runex export clink` output. There's no marker block to detect, so
/// we compare full file content against what would be emitted now and
/// only ask before overwriting if the on-disk content has actually
/// drifted. Identical content is a no-op (silent OK).
///
/// `config_path` is consulted so the export reflects the user's
/// keybind / abbr config (clink's lua bakes a `RUNEX_BIN` reference,
/// not abbreviation tables, so the dependency is light — but still
/// correct to thread through).
fn install_clink_lua(
    yes: bool,
    config_path: &Path,
    env: &dyn HomeDirResolver,
) -> Result<Integration, Box<dyn std::error::Error>> {
    use crate::infra::integration_check::{check_clink_lua_freshness, IntegrationCheck};

    // Compute the canonical export content for *this* runex binary.
    let bin = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "runex".to_string());
    let (_path, config, _err) = resolve_config_opt(Some(config_path));
    let new_content = crate::app::shell_export::export_script(Shell::Clink, &bin, config.as_ref());

    let install_path = runex_init::clink_lua_install_path_with_resolver(env);

    // Decide what to do based on what's already on disk at any of the
    // probe paths. We only write to `install_path`; the freshness check
    // is purely informational ("would this PR-style overwrite be a no-op?").
    let probe = check_clink_lua_freshness(
        &new_content,
        &crate::infra::integration_check::default_clink_lua_paths(),
    );
    match probe {
        IntegrationCheck::Ok { detail, .. } => {
            println!("clink integration already up-to-date ({detail}).");
            return Ok(Integration::Installed(None));
        }
        IntegrationCheck::Outdated { path, .. } => {
            let msg = format!(
                "clink lua at {} is out of date. Overwrite with the current export?",
                sanitize_for_display(&path.display().to_string())
            );
            if !(yes || prompt_confirm(&msg)) {
                println!("Skipped clink integration update.");
                return Ok(Integration::Installed(None));
            }
        }
        IntegrationCheck::Skipped { .. } | IntegrationCheck::Missing { .. } => {
            // No clink lua on disk yet; ask before creating it.
            let msg = format!(
                "Write clink integration to {}?",
                sanitize_for_display(&install_path.display().to_string())
            );
            if !(yes || prompt_confirm(&msg)) {
                println!("Skipped clink integration.");
                return Ok(Integration::Declined);
            }
        }
    }

    write_clink_lua_safely(&install_path, &new_content)?;
    println!(
        "Wrote clink integration to {}",
        sanitize_for_display(&install_path.display().to_string())
    );
    Ok(Integration::Installed(None))
}

/// Write `contents` to `install_path` with two safety properties the
/// previous `std::fs::write` call did not give us:
///
///   1. **Refuse to follow a symlink at `install_path`.** An attacker
///      who can place a symlink in the user's clink scripts directory
///      could otherwise redirect the write to any file the runex
///      process can write (same threat model as the rcfile path). The
///      check uses `symlink_metadata`, which on Windows also catches
///      directory junctions and other reparse points.
///   2. **Atomic replace via sibling temp + rename.** A crash partway
///      through `std::fs::write` would leave a half-written lua file
///      that clink would then load and fail to parse on the next cmd
///      window. Writing to a sibling temp first and renaming on
///      success gives the user either the old content or the new
///      content, never something between.
fn write_clink_lua_safely(install_path: &Path, contents: &str) -> CmdResult {
    let parent = install_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            Box::<dyn std::error::Error>::from(format!(
                "clink lua install path has no parent directory: {}",
                sanitize_for_display(&install_path.display().to_string())
            ))
        })?;
    std::fs::create_dir_all(parent)?;

    if let Ok(meta) = std::fs::symlink_metadata(install_path)
        && meta.file_type().is_symlink() {
            return Err(Box::<dyn std::error::Error>::from(format!(
                "refusing to write through a symlink at {}",
                sanitize_for_display(&install_path.display().to_string())
            )));
        }

    let file_name = install_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            Box::<dyn std::error::Error>::from(format!(
                "clink lua install path has no file name: {}",
                sanitize_for_display(&install_path.display().to_string())
            ))
        })?;
    let tmp_path = parent.join(format!(".{file_name}.runex.tmp"));
    // Best-effort cleanup of a stale temp from a previous crash.
    let _ = std::fs::remove_file(&tmp_path);

    let mut tmp_opts = std::fs::OpenOptions::new();
    tmp_opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        tmp_opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut tmp_file = tmp_opts.open(&tmp_path)?;
    tmp_file.write_all(contents.as_bytes())?;
    tmp_file.sync_all()?;
    drop(tmp_file);

    if let Err(e) = std::fs::rename(&tmp_path, install_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(Box::new(e));
    }
    Ok(CmdOutcome::Ok)
}

/// Refresh every existing integration cache file silently.
/// Called from `cmd::add_remove::handle_add` /
/// `handle_remove` after the user's `config.toml` has been edited
/// so the cached scripts pick up the new abbreviation table on the
/// next shell startup without needing an explicit `runex init`.
///
/// Strategy:
///
/// 1. For each shell whose cache layout we own (bash/zsh/pwsh/nu),
///    resolve the cache path. Skip the shell if the path can't be
///    resolved (no XDG_CACHE_HOME / HOME signal).
/// 2. Skip the shell if the cache file does not exist — the user
///    has not run `runex init <shell>`, so there's nothing to
///    refresh.
/// 3. Otherwise, regenerate the cache content and atomically
///    rewrite via `infra::integration_cache::write_cache_file`.
///
/// Failures on individual shells are surfaced via stderr but do
/// not abort the caller. The intent is "best-effort refresh"; a
/// transient I/O error on one shell's cache must not stop a
/// successful `runex add` from reporting success.
///
/// `config_path` is consulted to load the freshly-edited config so
/// any abbreviation rule changes are reflected in the regenerated
/// per-shell hook table. Falls back to `None` if config can't be
/// loaded; the cache still regenerates with whatever resolver
/// state is available.
pub(crate) fn refresh_existing_caches(
    config_path: &Path,
    env: &dyn HomeDirResolver,
) {
    // Reload the config under the new state so rule changes
    // (`runex add` / `runex remove` mutations) reach the cache
    // body. resolve_config_opt is graceful: a parse failure or
    // missing file means we still rewrite caches (with empty
    // abbr table) rather than silently ignoring the refresh.
    let (_path, config, _err) = resolve_config_opt(Some(config_path));
    // The two warnings keep their pre-`config reload` wording exactly.
    for outcome in refresh_caches_with(config.as_ref(), env) {
        match outcome {
            CacheRefresh::Failed { shell, path: None, error } => {
                eprintln!("warning: cache refresh skipped for {shell:?} (cannot resolve path: {error})");
            }
            CacheRefresh::Failed { shell, path: Some(path), error } => {
                eprintln!(
                    "warning: failed to refresh {shell:?} cache at {}: {error}",
                    sanitize_for_display(&path.display().to_string())
                );
            }
            CacheRefresh::Refreshed { .. } | CacheRefresh::NotInstalled { .. } => {}
        }
    }
}

/// What happened to one shell's integration cache during a refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CacheRefresh {
    /// The cache existed and was rewritten from `config` at this path.
    Refreshed { shell: Shell, path: PathBuf },
    /// No cache file: the user never ran `runex init <shell>`.
    NotInstalled { shell: Shell },
    /// The cache could not be located (`path: None`), inspected, or
    /// rewritten. `error` is the underlying error's message; callers
    /// decide whether to print `path` alongside it.
    Failed { shell: Shell, path: Option<PathBuf>, error: String },
}

/// Rewrite every installed integration cache from `config` and report
/// the outcome per cache-eligible shell (bash / zsh / pwsh / nu; clink
/// keeps a static lua file outside this layout). Shells without a
/// cache file are reported as [`CacheRefresh::NotInstalled`] and never
/// created here — only `runex init <shell>` opts a shell in. Callers
/// decide how loud to be: `add` / `remove` warn on failures, `config
/// reload` prints the whole report.
pub(crate) fn refresh_caches_with(
    config: Option<&crate::domain::model::Config>,
    env: &dyn HomeDirResolver,
) -> Vec<CacheRefresh> {
    use crate::infra::integration_cache::{
        cache_header, cache_path, comment_prefix_for, write_cache_file,
    };

    let bin = crate::util::path::current_exe_or_default("runex");
    [Shell::Bash, Shell::Zsh, Shell::Pwsh, Shell::Nu]
        .into_iter()
        .filter_map(|shell| {
            let target = match cache_path(shell, env) {
                Ok(Some(p)) => p,
                Ok(None) => return None,
                Err(e) => {
                    return Some(CacheRefresh::Failed { shell, path: None, error: e.to_string() })
                }
            };
            // `Path::is_file` folds every stat error into "no": a cache
            // directory we cannot read would be reported as never
            // installed, with a `runex init` hint and a clean exit.
            // Only NotFound means not installed.
            match std::fs::metadata(&target) {
                Ok(meta) if meta.is_file() => {}
                Ok(_) => {
                    return Some(CacheRefresh::Failed {
                        shell,
                        path: Some(target),
                        error: "cache path is not a regular file".to_string(),
                    })
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Some(CacheRefresh::NotInstalled { shell })
                }
                Err(e) => {
                    let error = format!(
                        "cannot inspect cache at {}: {e}",
                        sanitize_for_display(&target.display().to_string())
                    );
                    return Some(CacheRefresh::Failed { shell, path: Some(target), error });
                }
            }
            let header = cache_header(comment_prefix_for(shell), &bin);
            let body = crate::app::shell_export::export_script(shell, &bin, config);
            Some(match write_cache_file(&target, &format!("{header}{body}")) {
                Ok(()) => CacheRefresh::Refreshed { shell, path: target },
                Err(e) => CacheRefresh::Failed { shell, path: Some(target), error: e.to_string() },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! Inline integration of `cmd::init::handle` with an
    //! [`EnvHomeDir`] resolver. Exercises the production code path
    //! end-to-end without touching the real filesystem outside the
    //! test's tempdir, and without mutating process env vars.
    //!
    //! They prove the resolver is wired through *production*
    //! `handle`, not only through the `_with` suffix helpers.

    use super::*;
    use crate::infra::env::EnvHomeDir;
    use std::collections::HashMap;

    #[test]
    fn given_integration_already_sourced_when_refresh_is_declined_then_it_counts_as_installed() {
        let rc = PathBuf::from("rc");
        assert!(matches!(
            declined_rcfile_prompt(true, rc.clone()),
            Integration::Installed(Some(p)) if p == rc
        ));
        assert!(matches!(declined_rcfile_prompt(false, rc), Integration::Declined));
    }


    fn env_with(home: &std::path::Path) -> EnvHomeDir<impl Fn(&str) -> Option<String> + Send + Sync> {
        let owned: HashMap<String, String> = HashMap::from([(
            "HOME".to_string(),
            home.to_string_lossy().into_owned(),
        )]);
        EnvHomeDir::new(move |n| owned.get(n).cloned())
    }

    #[test]
    fn refresh_caches_with_reports_a_directory_at_the_cache_path() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cache_root = tmp.path().join("cache");
        let owned: HashMap<String, String> = HashMap::from([
            ("HOME".to_string(), tmp.path().to_string_lossy().into_owned()),
            ("XDG_CACHE_HOME".to_string(), cache_root.to_string_lossy().into_owned()),
        ]);
        let env = EnvHomeDir::new(move |n| owned.get(n).cloned());
        let bash_cache = crate::infra::integration_cache::cache_path(Shell::Bash, &env)
            .unwrap()
            .unwrap();
        assert!(bash_cache.starts_with(&cache_root), "cache must stay in the tempdir");
        std::fs::create_dir_all(&bash_cache).unwrap();

        let report = refresh_caches_with(None, &env);

        assert_eq!(
            report,
            vec![
                CacheRefresh::Failed {
                    shell: Shell::Bash,
                    path: Some(bash_cache),
                    error: "cache path is not a regular file".to_string(),
                },
                CacheRefresh::NotInstalled { shell: Shell::Zsh },
                CacheRefresh::NotInstalled { shell: Shell::Pwsh },
                CacheRefresh::NotInstalled { shell: Shell::Nu },
            ]
        );
    }

    #[test]
    fn given_no_config_when_init_names_an_unknown_shell_then_it_fails_before_creating_the_config() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let home = tmp.path();
        let env = env_with(home);
        let cfg_path = home.join("config.toml");

        let err = handle(cfg_path.clone(), Some("fish"), true, &env)
            .expect_err("unknown shell must be an error");
        assert!(err.to_string().contains("unknown shell 'fish'"), "{err}");
        assert!(!cfg_path.exists(), "config must not be created: {:?}", cfg_path);
    }

    #[test]
    fn handle_writes_bashrc_under_env_home_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let home = tmp.path();
        let env = env_with(home);
        let cfg_path = home.join("config.toml");

        let outcome = handle(cfg_path.clone(), Some("bash"), true, &env)
            .expect("handle must succeed");
        assert!(matches!(outcome, CmdOutcome::Ok));

        assert!(cfg_path.is_file(), "config file must be created at {:?}", cfg_path);
        let bashrc = home.join(".bashrc");
        assert!(bashrc.is_file(), "bashrc must be created at {:?}", bashrc);
        let body = std::fs::read_to_string(&bashrc).unwrap();
        assert!(
            body.contains(crate::infra::integration_check::RUNEX_INIT_MARKER),
            "bashrc must contain the runex marker: {body}"
        );
    }

    /// `runex --config <path> init bash` must generate the
    /// integration cache from the config at `<path>`, not from the
    /// default config resolution. Regression: the cache body (bake
    /// dispatcher table, trigger keybinds) silently came from the
    /// default config while the seed file was written to `<path>`.
    #[test]
    fn handle_generates_cache_from_config_override_path() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let home = tmp.path();
        let env = env_with(home);
        let cfg_path = home.join("custom-dir").join("myconf.toml");
        std::fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
        std::fs::write(
            &cfg_path,
            "version = 1\n[[abbr]]\nkey = \"zzz9custom\"\nexpand = \"echo custom\"\n",
        )
        .unwrap();

        handle(cfg_path.clone(), Some("bash"), true, &env).expect("handle must succeed");

        let cache = crate::infra::integration_cache::cache_path(Shell::Bash, &env)
            .unwrap()
            .unwrap();
        let body = std::fs::read_to_string(&cache).expect("bash cache must exist");
        assert!(
            body.contains("zzz9custom"),
            "cache must be generated from the override config (bake table must contain its abbr): {body}"
        );
    }

    #[test]
    fn handle_is_idempotent_for_rcfile_integration() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let home = tmp.path();
        let env = env_with(home);
        let cfg_path = home.join("config.toml");

        handle(cfg_path.clone(), Some("zsh"), true, &env).expect("first handle");
        let zshrc = home.join(".zshrc");
        let first = std::fs::read_to_string(&zshrc).unwrap();

        handle(cfg_path.clone(), Some("zsh"), true, &env).expect("second handle");
        let second = std::fs::read_to_string(&zshrc).unwrap();

        assert_eq!(
            first, second,
            "rerunning handle must not duplicate the integration block"
        );
    }
}
