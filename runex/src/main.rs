//! `runex` — cross-shell abbreviation expansion CLI.
//!
//! ## Layering
//!
//! ```text
//!   cmd    → app, infra, util, domain (data types and pure helpers)
//!   app    → domain, infra
//!   util   → domain, infra
//!   infra  → domain
//!   domain → nothing
//! ```
//!
//! - `domain/`  — pure data types and rule-evaluation logic. No I/O,
//!   no env, no time. Imports from sibling layers are forbidden.
//! - `app/`     — orchestration / use-case wrappers. Composes
//!   `domain` types with `infra` adapters to answer "what should
//!   `runex doctor` actually check?", "what should `expand` return
//!   for this token?". No `std::fs::*` calls.
//! - `infra/`   — file system, environment, registry adapters.
//!   Implements injection traits (`HomeDirResolver`) for `app/`.
//!   `infra → domain`.
//! - `cmd/`     — per-subcommand handlers. Reach behaviour through
//!   `app/`, file, environment and cache access through `infra/`,
//!   and shared helpers through `util/`. The architecture
//!   test forbids `cmd → domain::{expand, hook}` and
//!   `cmd → domain::shell::export_script`.
//! - `util/`    — helpers shared by `cmd/*` (shell detection,
//!   prompt confirmation, command-existence factory). No
//!   command-specific policy. The command-existence factory takes
//!   the precache hint as an argument.
//!
//! `runex/tests/architecture.rs` checks every production line of
//! `infra` and `util` (`no_infra_to_app_imports`,
//! `no_util_to_app_imports`), the `use` lines of `domain`
//! and `cmd` (`no_domain_to_anyone_else_imports`,
//! `no_cmd_to_domain_behavior_imports`) and the `std::fs` calls in
//! `app` (`no_filesystem_calls_in_app_layer`), and
//! `every_module_belongs_to_a_layer` keeps every module inside one of
//! the layers above.

mod app;
mod cmd;
mod domain;
mod infra;
mod util;

use clap::{Parser, Subcommand};
use crate::app::config::load_config;
use crate::infra::config_store::default_config_path;
use crate::domain::model::Config;
use crate::domain::sanitize::sanitize_for_display;
use crate::domain::shell::Shell;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::Duration;

pub(crate) const ANSI_RESET: &str = "\x1b[0m";
pub(crate) const ANSI_GREEN: &str = "\x1b[32m";
pub(crate) const ANSI_RED: &str = "\x1b[31m";
pub(crate) const ANSI_YELLOW: &str = "\x1b[33m";
pub(crate) const GIT_COMMIT: Option<&str> = option_env!("RUNEX_GIT_COMMIT");

/// Visible width the `doctor` status tag is padded to: that of `[ERROR]`.
pub(crate) const CHECK_TAG_WIDTH: usize = "[ERROR]".len();

/// Maximum byte length of the `--bin` argument passed to `export`.
pub(crate) const MAX_BIN_LEN: usize = 255;

pub(crate) struct Spinner {
    done: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Spinner {
    pub(crate) fn start(message: &'static str) -> Self {
        if !io::stderr().is_terminal() {
            return Self {
                done: Arc::new(AtomicBool::new(true)),
                handle: None,
            };
        }

        let done = Arc::new(AtomicBool::new(false));
        let thread_done = Arc::clone(&done);
        let handle = thread::spawn(move || {
            let frames = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
            let mut i = 0usize;
            while !thread_done.load(Ordering::Relaxed) {
                eprint!("\r{} {}", frames[i % frames.len()], message);
                let _ = io::stderr().flush();
                i += 1;
                thread::sleep(Duration::from_millis(100));
            }
            eprint!("\r\x1b[2K");
            let _ = io::stderr().flush();
        });

        Self {
            done,
            handle: Some(handle),
        }
    }

    pub(crate) fn stop(mut self) {
        self.done.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Parser)]
#[command(name = "runex", about = "Rune-to-cast expansion engine")]
struct Cli {
    /// Output as JSON
    #[arg(long, global = true)]
    json: bool,

    /// Override config file path (overrides RUNEX_CONFIG env var)
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Prepend a directory to PATH for command existence checks
    #[arg(long, global = true, value_name = "DIR")]
    path_prepend: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Expand a token to its cast
    Expand {
        /// The token to expand, as typed before the trigger key
        #[arg(long)]
        token: String,
        /// Print diagnostic output instead of the final expansion
        #[arg(long)]
        dry_run: bool,
        /// Current shell (bash, zsh, pwsh, clink, nu); auto-detected if omitted
        #[arg(long, value_name = "SHELL")]
        shell: Option<String>,
    },
    /// List all abbreviations (optionally filtered to one exact key)
    List {
        /// If given, show only the rule whose key matches exactly
        #[arg(value_name = "FILTER")]
        filter: Option<String>,
        /// Current shell (bash, zsh, pwsh, clink, nu); auto-detected if omitted
        #[arg(long, value_name = "SHELL")]
        shell: Option<String>,
    },
    /// Check environment health
    Doctor {
        /// Skip shell alias conflict checks (avoids spawning pwsh/bash)
        #[arg(long)]
        no_shell_aliases: bool,
        /// Show full error details (e.g. multi-line parse errors)
        #[arg(long)]
        verbose: bool,
        /// Warn about unknown fields in config (catches typos like `[[abr]]`)
        #[arg(long)]
        strict: bool,
    },
    /// Show build version information
    Version,
    /// Show the licenses of runex and of the libraries inside it
    Licenses,
    /// Export shell integration script
    Export {
        /// Target shell: bash, zsh, pwsh, clink, nu
        shell: String,
        /// Binary name (or absolute path) baked into the generated script.
        /// When omitted, defaults to the absolute path of the running
        /// runex binary (`current_exe()`). Pass `--bin runex` explicitly
        /// to keep the legacy bare-name behaviour for hand-managed
        /// dotfiles that source `runex export bash` from a different
        /// runex installation than the one that wrote them.
        #[arg(long)]
        bin: Option<String>,
    },
    /// Show what a token expands to (and why it may be skipped)
    Which {
        /// The abbreviation key to look up
        token: String,
        /// Show detailed reasoning
        #[arg(long)]
        why: bool,
        /// Current shell (bash, zsh, pwsh, clink, nu); auto-detected if omitted
        #[arg(long, value_name = "SHELL")]
        shell: Option<String>,
    },
    /// Pre-compute command existence cache for shell startup.
    ///
    /// Hidden: shell templates do not call this subcommand, because
    /// the hook subcommand evaluates `when_command_exists` per keypress.
    /// It stays callable for scripts that still invoke it.
    #[command(hide = true)]
    Precache {
        /// Target shell: bash, zsh, pwsh, clink, nu
        #[arg(long, value_name = "SHELL")]
        shell: String,
        /// Print the list of commands to check (for external resolution)
        #[arg(long)]
        list_commands: bool,
        /// Use externally resolved command existence results instead of which
        #[arg(long, value_name = "RESOLVED")]
        resolved: Option<String>,
    },
    /// Show per-phase timing breakdown of the expand flow
    Timings {
        /// Abbreviation key to time (if omitted, times all keys)
        key: Option<String>,
        /// Current shell (bash, zsh, pwsh, clink, nu); auto-detected if omitted
        #[arg(long, value_name = "SHELL")]
        shell: Option<String>,
    },
    /// Add an abbreviation rule to the config file
    Add {
        /// Abbreviation key (e.g. "gcm")
        key: String,
        /// Expansion text (e.g. "git commit -m")
        expand: String,
        /// Only expand when these commands exist on PATH
        #[arg(long, value_name = "CMD", num_args = 1..)]
        when: Option<Vec<String>>,
    },
    /// Remove an abbreviation rule from the config file
    Remove {
        /// Abbreviation key to remove
        key: String,
    },
    /// Locate, inspect and reload the active config file
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Initialize runex: create config and add shell integration
    Init {
        /// Target shell (bash, zsh, pwsh, clink, nu). When omitted,
        /// runex auto-detects from $SHELL / $PSModulePath.
        shell: Option<String>,
        /// Skip confirmation prompts
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Read the system clipboard and write the text to stdout.
    /// Hidden — only intended caller is the nu Ctrl+V binding generated
    /// by `runex export nu` when `[keybind.paste_intercept]` is set.
    /// Exit code 1 with a stderr hint when no clipboard provider is
    /// available (e.g. Linux without xclip / wl-clipboard / xsel).
    #[command(hide = true)]
    PasteClipboard,
    /// Per-keystroke hook — called by the shell integration wrapper on every
    /// trigger-key press. Returns shell-specific eval text describing the new
    /// buffer/cursor state. When the config cannot be loaded it returns an
    /// action that inserts a plain space.
    #[command(hide = true, group = clap::ArgGroup::new("buffer").required(true))]
    Hook {
        /// Target shell: bash, zsh, pwsh, clink, nu
        #[arg(long, value_name = "SHELL")]
        shell: String,
        /// Current buffer contents. Exactly one of `--line` / `--line-hex`.
        #[arg(long, group = "buffer")]
        line: Option<String>,
        /// Current buffer contents as uppercase or lowercase hex of the
        /// UTF-8 bytes. clink and pwsh use this form because both reach
        /// runex through a layer that rewrites argument text: clink's
        /// only path is a cmd.exe command line, which cannot carry `"`,
        /// `%` or `!` inside an argument, and PowerShell rewrites a
        /// leading `~` while Windows PowerShell 5.1 re-splits an
        /// argument containing `"`.
        #[arg(long, value_name = "HEX", group = "buffer")]
        line_hex: Option<String>,
        /// Current cursor position. Shells pass this in their own native
        /// unit: bash, zsh, clink, and nu count Unicode scalar values
        /// (= chars); pwsh counts UTF-16 code units (its PSReadLine /
        /// .NET native unit). `cmd::hook` converts to a byte offset
        /// via `app::hook::shell_cursor_to_byte` before handing the
        /// value to the domain layer (issue #6).
        #[arg(long)]
        cursor: usize,
        /// True if a paste is in progress (pwsh). When set, the hook skips
        /// expansion and emits a plain space-insert action.
        #[arg(long)]
        paste_pending: bool,
    },
}

/// `runex config` sub-actions. Naming mirrors the OS commands users
/// already know: `where` prints the resolved path (where.exe /
/// which), `type` streams the contents to stdout (type / cat), and
/// `show` opens the file with the OS-associated application
/// (Start-Process / open / xdg-open).
#[derive(Subcommand)]
enum ConfigAction {
    /// Open the config file with the OS-associated application
    Show,
    /// Print the config file contents to stdout
    Type,
    /// Print the resolved config file path
    Where,
    /// Regenerate the installed shell integration caches from the
    /// config file (after editing it by hand)
    Reload,
}


/// Load config, erroring if the path or parse fails. Used by commands that
/// require a valid config (Expand, List, Which).
pub(crate) fn resolve_config(
    config_override: Option<&Path>,
) -> Result<(PathBuf, Config), Box<dyn std::error::Error>> {
    if let Some(path) = config_override {
        let config = load_config(path).map_err(|e| {
            format!("failed to load config {}: {e}", sanitize_for_display(&path.display().to_string()))
        })?;
        return Ok((path.to_path_buf(), config));
    }
    let path = default_config_path()?;
    let config = load_config(&path).map_err(|e| {
        format!("failed to load config {}: {e}", sanitize_for_display(&path.display().to_string()))
    })?;
    Ok((path, config))
}

/// Load config, returning None on failure. Used by commands that degrade
/// gracefully when config is absent (Doctor, Export).
///
/// Returns the config path, the parsed config (or None), and the error message if parsing failed.
pub(crate) fn resolve_config_opt(config_override: Option<&Path>) -> (PathBuf, Option<Config>, Option<String>) {
    if let Some(path) = config_override {
        let result = load_config(path);
        let err = result.as_ref().err().map(|e| e.to_string());
        return (path.to_path_buf(), result.ok(), err);
    }
    let path = default_config_path().unwrap_or_default();
    let result = load_config(&path);
    let err = result.as_ref().err().map(|e| e.to_string());
    (path, result.ok(), err)
}


/// Compute the precache fingerprint for the current environment.
pub(crate) fn compute_precache_fingerprint(config_path: &Path, shell: &str) -> String {
    let path_env = std::env::var("PATH").unwrap_or_default();
    let mtime = crate::app::precache::config_mtime(config_path);
    crate::app::precache::compute_fingerprint(&path_env, mtime, shell)
}

/// Per-invocation runtime context shared by every command handler
/// that needs config + resolved shell + a `command_exists` probe.
///
/// `build` (for `which` and `expand`) and `build_optional` (for
/// `hook` and `doctor`) resolve the config and the shell, compute
/// the precache fingerprint, load the matching precache hint and
/// build `command_exists` with `make_command_exists_owned`, so the
/// precache policy is one `precache_enabled` argument per command.
/// `timings` and `precache` run the sequence themselves.
///
/// `command_exists` is `Box<dyn Fn>` so the context is movable;
/// the underlying closure owns its `path_prepend` so the context
/// has no lifetime parameter.
pub(crate) struct AppContext {
    pub(crate) config: Config,
    /// `None` only when `--shell` was omitted *and* the command is
    /// shell-agnostic (e.g. `list` shows all shells). Most handlers
    /// fall back to `Shell::Bash` themselves; `AppContext` keeps the
    /// raw `Option` so each handler can decide.
    pub(crate) shell: Option<Shell>,
    pub(crate) command_exists: Box<dyn Fn(&str) -> bool>,
}

impl AppContext {
    /// Build a context for commands that *require* a loadable config
    /// (`which`, `expand`). Fails fast if the config is missing or
    /// unparseable.
    ///
    /// `precache_enabled` controls whether the `command_exists`
    /// closure consults the on-disk precache hint. `which` and
    /// `expand` pass `true`. `build_optional` takes the same flag:
    /// `hook` passes `true`, and `doctor`, which must check live,
    /// passes `false`.
    pub(crate) fn build(
        config_flag: Option<&Path>,
        shell_flag: Option<&str>,
        path_prepend: Option<&Path>,
        precache_enabled: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (config_path, config) = resolve_config(config_flag)?;
        Self::assemble(config_path, config, shell_flag, path_prepend, precache_enabled)
    }

    /// Graceful variant: missing/unparseable config is *not* a hard
    /// error; callers (`hook`, `doctor`) want to keep running and
    /// surface the error themselves rather than abort. Returns the
    /// parse-error message in `parse_error` when applicable.
    ///
    /// `OptionalContext` holds `Option<Config>` so the caller can
    /// branch on absence.
    pub(crate) fn build_optional(
        config_flag: Option<&Path>,
        shell_flag: Option<&str>,
        path_prepend: Option<&Path>,
        precache_enabled: bool,
    ) -> OptionalContext {
        let (config_path, config_opt, parse_error) = resolve_config_opt(config_flag);
        let shell = resolve_shell(shell_flag).ok().flatten();
        let resolved_shell = shell.unwrap_or(Shell::Bash);
        let fingerprint = compute_precache_fingerprint(
            &config_path,
            &format!("{resolved_shell:?}").to_lowercase(),
        );
        let hint = precache_enabled
            .then(|| crate::app::precache::load_cache(&fingerprint))
            .flatten()
            .map(|cache| cache.commands);
        let command_exists: Box<dyn Fn(&str) -> bool> = Box::new(make_command_exists_owned(
            path_prepend.map(|p| p.to_path_buf()),
            hint,
        ));
        OptionalContext {
            config_path,
            config: config_opt,
            parse_error,
            command_exists,
        }
    }

    fn assemble(
        config_path: PathBuf,
        config: Config,
        shell_flag: Option<&str>,
        path_prepend: Option<&Path>,
        precache_enabled: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let shell = resolve_shell(shell_flag)?;
        let resolved_shell = shell.unwrap_or(Shell::Bash);
        let fingerprint = compute_precache_fingerprint(
            &config_path,
            &format!("{resolved_shell:?}").to_lowercase(),
        );
        let hint = precache_enabled
            .then(|| crate::app::precache::load_cache(&fingerprint))
            .flatten()
            .map(|cache| cache.commands);
        let command_exists: Box<dyn Fn(&str) -> bool> = Box::new(make_command_exists_owned(
            path_prepend.map(|p| p.to_path_buf()),
            hint,
        ));
        Ok(Self {
            config,
            shell,
            command_exists,
        })
    }
}

/// Context for commands that must survive a missing or broken config
/// (`hook`, `doctor`): `config` is optional, and the path tried and
/// the load error are carried forward for `doctor` to report.
pub(crate) struct OptionalContext {
    pub(crate) config_path: PathBuf,
    pub(crate) config: Option<Config>,
    pub(crate) parse_error: Option<String>,
    pub(crate) command_exists: Box<dyn Fn(&str) -> bool>,
}

/// Items at crate root use the util fns directly. cmd/* and util/*
/// reach the rest of util via fully-qualified paths. The only
/// crate-root callers of these are `AppContext` (both) and the
/// `Commands::List` dispatch arm (`resolve_shell`).
use util::path::make_command_exists_owned;
use util::shell::resolve_shell;

#[cfg(test)]
use util::prompt::{prompt_confirm_from, MAX_CONFIRM_BYTES, MAX_RC_FILE_BYTES};


/// Maximum byte length accepted for `--token` (expand) and `which <token>`.
/// Tokens longer than any possible abbr key (MAX_KEY_BYTES = 1024 in config.rs)
/// can never match and would cause needless memory allocation in sanitize_for_display.
pub(crate) const MAX_TOKEN_BYTES: usize = 1_024;

/// Outcome of a CLI subcommand handler. The handler reports either
/// success (the process should exit 0) or a request to exit with a
/// non-zero code. `main()` is the *only* function that calls
/// `process::exit` — handlers return outcomes so they can be
/// exercised from unit tests without taking the test process down
/// with them. Unrecoverable errors still bubble up via the `Err`
/// variant of `CmdResult`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CmdOutcome {
    /// Handler succeeded; main exits with 0.
    Ok,
    /// Handler requests a specific exit code (typically 1 for
    /// validation failures or doctor-found-errors). Used in place
    /// of `std::process::exit(n)` inside handlers.
    ExitCode(i32),
}

pub(crate) type CmdResult = Result<CmdOutcome, Box<dyn std::error::Error>>;

// Per-subcommand handlers live in `cmd::*`. run()'s dispatch just
// forwards there.



/// Maximum byte length of the `--line` value `runex hook` will
/// process. The hook runs on every keystroke, so the worst-case cost
/// of token extraction and is_command_position scanning has to stay
/// bounded. 16 KiB is far above any realistic shell buffer (a long
/// pasted command is typically a few KiB at most) and comfortably
/// below the Windows `CreateProcess` ~32 KiB argv limit, which lets
/// integration tests feed an oversize value through argv without
/// exceeding the OS cap before our own.
///
/// When the cap is exceeded the handler short-circuits to InsertSpace
/// at the cursor and returns. This is the same fall-back the trigger
/// key would have produced anyway, so the user only loses expansion
/// on that single keypress.
pub(crate) const MAX_HOOK_LINE_BYTES: usize = 16 * 1024;

/// The single point of `process::exit` for the whole CLI. Handlers
/// never call `std::process::exit` themselves: they return
/// `CmdOutcome::ExitCode(n)` and `main` translates that here, so a test
/// can call a handler and inspect its outcome without the process
/// dying. An error from `run` is printed as `error: <message>` and
/// exits with 1. The message can quote the config file, so characters
/// unsafe for a terminal are stripped; newlines stay.
fn main() {
    let outcome = run().unwrap_or_else(|e| {
        eprintln!(
            "error: {}",
            crate::domain::sanitize::sanitize_multiline_for_display(&e.to_string())
        );
        CmdOutcome::ExitCode(1)
    });
    if let CmdOutcome::ExitCode(code) = outcome {
        std::process::exit(code);
    }
}

/// Parse the command line and run the chosen subcommand. An error is
/// returned to `main`, which prints its message.
fn run() -> CmdResult {
    let cli = Cli::parse();

    let outcome: CmdOutcome = match cli.command {
        Commands::Version => cmd::version::handle(cli.json)?,
        Commands::Licenses => cmd::licenses::handle()?,
        Commands::List { filter, shell: shell_str } => {
            let (_config_path, config) = resolve_config(cli.config.as_deref())?;
            let shell = resolve_shell(shell_str.as_deref())?;
            cmd::list::handle(&config, shell, cli.json, filter.as_deref())?
        }
        Commands::Which { token, why, shell: shell_str } => {
            let ctx = AppContext::build(
                cli.config.as_deref(),
                shell_str.as_deref(),
                cli.path_prepend.as_deref(),
                true,
            )?;
            cmd::which::handle(
                token,
                &ctx.config,
                ctx.shell.unwrap_or(Shell::Bash),
                &*ctx.command_exists,
                cli.json,
                why,
            )?
        }
        Commands::Expand { token, dry_run, shell: shell_str } => {
            let ctx = AppContext::build(
                cli.config.as_deref(),
                shell_str.as_deref(),
                cli.path_prepend.as_deref(),
                true,
            )?;
            cmd::expand::handle(
                token,
                &ctx.config,
                ctx.shell.unwrap_or(Shell::Bash),
                &*ctx.command_exists,
                cli.json,
                dry_run,
            )?
        }
        Commands::Export { shell, bin } => cmd::export::handle(shell, bin, cli.config.as_deref())?,
        // bin is Option<String>: None => current_exe() default, Some(s) => verbatim
        Commands::Doctor { no_shell_aliases, verbose, strict } => cmd::doctor::handle(
            cli.config.as_deref(),
            cli.path_prepend.as_deref(),
            no_shell_aliases,
            verbose,
            strict,
            cli.json,
        )?,
        Commands::Precache { shell, list_commands, resolved } => cmd::precache::handle(
            shell,
            list_commands,
            resolved,
            cli.config.as_deref(),
            cli.path_prepend.as_deref(),
        )?,
        Commands::Timings { key, shell: shell_str } => cmd::timings::handle(
            key,
            shell_str,
            cli.config.as_deref(),
            cli.path_prepend.as_deref(),
            cli.json,
        )?,
        Commands::Init { shell, yes } => {
            let config_path = if let Some(p) = cli.config.as_deref() {
                p.to_path_buf()
            } else {
                default_config_path()?
            };
            cmd::init::handle(
                config_path,
                shell.as_deref(),
                yes,
                &infra::env::SystemHomeDir,
            )?
        }
        Commands::PasteClipboard => cmd::paste_clipboard::handle()?,
        Commands::Hook { shell, line, line_hex, cursor, paste_pending } => {
            let line = cmd::hook::resolve_line(line, line_hex)?;
            cmd::hook::handle(
                &shell,
                &line,
                cursor,
                paste_pending,
                cli.config.as_deref(),
                cli.path_prepend.as_deref(),
            )?
        }
        Commands::Add { key, expand, when } => {
            let config_path = if let Some(p) = cli.config.as_deref() {
                p.to_path_buf()
            } else {
                default_config_path()?
            };
            cmd::add_remove::handle_add(
                &config_path,
                &key,
                &expand,
                when.as_deref(),
                &infra::env::SystemHomeDir,
            )?
        }
        Commands::Remove { key } => {
            let config_path = if let Some(p) = cli.config.as_deref() {
                p.to_path_buf()
            } else {
                default_config_path()?
            };
            cmd::add_remove::handle_remove(&config_path, &key, &infra::env::SystemHomeDir)?
        }
        Commands::Config { action } => {
            let config_path = if let Some(p) = cli.config.as_deref() {
                p.to_path_buf()
            } else {
                default_config_path()?
            };
            match action {
                ConfigAction::Show => cmd::config::handle_show(&config_path)?,
                ConfigAction::Type => cmd::config::handle_type(&config_path)?,
                ConfigAction::Where => cmd::config::handle_where(&config_path, cli.json)?,
                ConfigAction::Reload => {
                    cmd::config::handle_reload(&config_path, &infra::env::SystemHomeDir)?
                }
            }
        }
    };

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod command_exists {

    #[test]
    /// `cargo` is guaranteed to be on PATH in a Rust build environment.
    fn make_command_exists_no_prepend_uses_which() {
        let exists = crate::util::path::make_command_exists(None, None);
        assert!(exists("cargo"));
        assert!(!exists("__runex_fake_cmd_that_does_not_exist__"));
    }

    #[test]
    fn make_command_exists_prepend_finds_file() {
        let dir = tempfile::tempdir().unwrap();
        let fake_bin = dir.path().join("myfaketool");
        std::fs::write(&fake_bin, b"").unwrap();
        let exists = crate::util::path::make_command_exists(Some(dir.path()), None);
        assert!(exists("myfaketool"));
        assert!(!exists("__runex_other_fake__"));
    }

    #[test]
    fn make_command_exists_rejects_a_name_with_a_path_separator() {
        // `sub/tool` exists under the prepend dir, so only the bare-name
        // check stops `dir.join(cmd)` from finding it.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub").join("tool"), b"").unwrap();
        let mut names = vec!["sub/tool"];
        #[cfg(windows)]
        names.push("sub\\tool");
        #[cfg(not(windows))]
        for name in ["a\\b", "a:b"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
            names.push(name);
        }
        let borrowed = crate::util::path::make_command_exists(Some(dir.path()), None);
        let owned =
            crate::util::path::make_command_exists_owned(Some(dir.path().to_path_buf()), None);
        for name in names {
            assert!(!borrowed(name), "borrowed accepted {name:?}");
            assert!(!owned(name), "owned accepted {name:?}");
        }
    }

    /// On Windows, child cmd.exe processes spawned by clink's lua `io.popen`
    /// inherit only a subset of the user's PATH (the User-scope PATH from the
    /// registry is sometimes missing). A binary in `~/.cargo/bin` (which is
    /// always in HKCU User PATH for a Rust developer machine, but isn't
    /// in the system PATH) must still be discoverable by `command_exists`.
    ///
    /// This test simulates that environment: it strips PATH down to a minimal
    /// system value and verifies that we can still find a known cargo-installed
    /// binary by consulting the registry's User PATH.
    #[test]
    #[cfg(windows)]
    #[serial_test::serial(env_path)]
    fn make_command_exists_finds_user_path_binary_when_process_path_is_minimal() {
        // `serial(env_path)` shares an exclusion group with the
        // precache fingerprint tests in `mod app_context`: this test
        // mutates $PATH, they read it, and they would otherwise
        // produce flakes when run in parallel on Windows.

        // Probe whether cargo is on the registry User PATH; if not, this test
        // can't reliably assert anything (e.g. CI without cargo in user PATH).
        let user_path = read_user_path_for_test();
        if !user_path
            .split(';')
            .any(|p| std::path::Path::new(&p.replace("%UserProfile%", &std::env::var("USERPROFILE").unwrap_or_default()))
                .join("cargo.exe").is_file())
        {
            eprintln!("skipping: cargo.exe not found via registry User PATH");
            return;
        }

        // Strip the process PATH to a minimal Windows system value.
        let original = std::env::var_os("PATH");
        // SAFETY: `serial(env_path)` keeps the other tests that touch PATH
        // from running alongside this one, and PATH is restored before returning.
        unsafe { std::env::set_var("PATH", r"C:\Windows\System32;C:\Windows"); }

        let exists = crate::util::path::make_command_exists(None, None);
        let found = exists("cargo");

        // SAFETY: see above.
        unsafe {
            match original {
                Some(v) => std::env::set_var("PATH", v),
                None => std::env::remove_var("PATH"),
            }
        }

        assert!(
            found,
            "make_command_exists must consult HKCU Environment Path on Windows so commands installed under the User PATH (e.g. ~/.cargo/bin) are discoverable even when the process PATH lacks them"
        );
    }

    #[cfg(windows)]
    fn read_user_path_for_test() -> String {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let env = match hkcu.open_subkey("Environment") {
            Ok(k) => k,
            Err(_) => return String::new(),
        };
        env.get_value("Path").unwrap_or_default()
    }

    } // mod command_exists

    /// Regression coverage for the `init` subcommand surface. The earlier
    /// implementation only accepted `-y`; doctor and the docs assumed
    /// `runex init <shell>` worked, leaving users following dead advice.
    mod init_cli {
        use super::*;
        use clap::Parser;

        #[test]
        fn init_without_args_parses() {
            let cli = Cli::try_parse_from(["runex", "init"]).expect("init parses without args");
            match cli.command {
                Commands::Init { shell, yes } => {
                    assert!(shell.is_none(), "no positional → shell must be None");
                    assert!(!yes, "no -y → yes must be false");
                }
                _ => panic!("expected Init"),
            }
        }

        #[test]
        fn init_with_shell_positional_parses() {
            let cli = Cli::try_parse_from(["runex", "init", "bash"]).expect("init bash parses");
            match cli.command {
                Commands::Init { shell, .. } => {
                    assert_eq!(shell.as_deref(), Some("bash"));
                }
                _ => panic!("expected Init"),
            }
        }

        #[test]
        fn init_with_shell_and_yes_parses() {
            let cli = Cli::try_parse_from(["runex", "init", "-y", "clink"])
                .expect("init -y clink parses");
            match cli.command {
                Commands::Init { shell, yes } => {
                    assert_eq!(shell.as_deref(), Some("clink"));
                    assert!(yes);
                }
                _ => panic!("expected Init"),
            }
        }
    }

    /// `init` reads the rc file to check for RUNEX_INIT_MARKER before appending.
    /// If the rc file is extremely large (e.g. corrupted or adversarially crafted),
    /// `read_to_string` would consume unbounded memory. `read_rc_content` must
    /// refuse files larger than MAX_RC_FILE_BYTES and return an empty string so
    /// that the marker check fails safe (appends as if unseen — idempotent).
    mod rc_file_size_limit {
        use super::*;

    #[test]
    fn read_rc_content_returns_content_for_normal_file() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        f.write_all(b"# runex-init\n").unwrap();
        let content = crate::util::prompt::read_rc_content(f.path());
        assert!(content.contains("# runex-init"), "normal rc file must be readable");
    }

    #[test]
    fn read_rc_content_returns_empty_for_oversized_file() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        f.write_all(&vec![b'x'; MAX_RC_FILE_BYTES + 1]).unwrap();
        let content = crate::util::prompt::read_rc_content(f.path());
        assert!(
            content.is_empty(),
            "read_rc_content must return empty string for oversized rc file"
        );
    }

    #[test]
    fn read_rc_content_returns_empty_for_missing_file() {
        let content = crate::util::prompt::read_rc_content(std::path::Path::new("/nonexistent/runex_test.rc"));
        assert!(content.is_empty(), "missing rc file must return empty string");
    }

    /// A file exactly at MAX_RC_FILE_BYTES must be read (boundary: <=, not <).
    /// This test exercises the single-fd size check introduced to close the TOCTOU
    /// race: the same fd used for metadata() is also used for the read, so there
    /// is no window for the file to be swapped between the size check and the read.
    #[test]
    fn read_rc_content_accepts_file_at_exact_size_limit() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        f.write_all(&vec![b'x'; MAX_RC_FILE_BYTES]).unwrap();
        let content = crate::util::prompt::read_rc_content(f.path());
        assert_eq!(
            content.len(),
            MAX_RC_FILE_BYTES,
            "read_rc_content must accept a file exactly at MAX_RC_FILE_BYTES"
        );
    }

    } // mod rc_file_size_limit

    /// `prompt_confirm` reads one line from stdin to get a y/N answer.
    /// Without a size limit, a caller piping 10 MB of data would cause
    /// `read_line()` to allocate a 10 MB String before returning, wasting memory.
    /// The internal `prompt_confirm_from` helper must cap reading at
    /// MAX_CONFIRM_BYTES so that oversized input is treated as "no" without
    /// accumulating it all.
    mod prompt_confirm_limit {
        use super::*;

    #[test]
    fn prompt_confirm_from_accepts_yes() {
        use std::io::BufReader;
        let input = b"y\n";
        let mut reader = BufReader::new(&input[..]);
        assert!(
            prompt_confirm_from(&mut reader),
            "prompt_confirm_from must return true for 'y\\n'"
        );
    }

    #[test]
    fn prompt_confirm_from_accepts_yes_long_form() {
        use std::io::BufReader;
        let input = b"yes\n";
        let mut reader = BufReader::new(&input[..]);
        assert!(
            prompt_confirm_from(&mut reader),
            "prompt_confirm_from must return true for 'yes\\n'"
        );
    }

    #[test]
    fn prompt_confirm_from_rejects_no() {
        use std::io::BufReader;
        let input = b"n\n";
        let mut reader = BufReader::new(&input[..]);
        assert!(
            !prompt_confirm_from(&mut reader),
            "prompt_confirm_from must return false for 'n\\n'"
        );
    }

    /// A line far exceeding MAX_CONFIRM_BYTES must be treated as "no",
    /// not buffered in full. The function must return false without OOM.
    #[test]
    fn prompt_confirm_from_rejects_oversized_input() {
        use std::io::BufReader;
        let huge = vec![b'y'; MAX_CONFIRM_BYTES + 1];
        let mut reader = BufReader::new(huge.as_slice());
        assert!(
            !prompt_confirm_from(&mut reader),
            "prompt_confirm_from must return false for input exceeding MAX_CONFIRM_BYTES"
        );
    }

    #[test]
    fn prompt_confirm_from_rejects_empty_input() {
        use std::io::BufReader;
        let input = b"";
        let mut reader = BufReader::new(&input[..]);
        assert!(
            !prompt_confirm_from(&mut reader),
            "prompt_confirm_from must return false for empty input (EOF)"
        );
    }

    } // mod prompt_confirm_limit

    /// `read_rc_content` reads the shell rc file to detect the RUNEX_INIT_MARKER.
    /// It must reject non-regular files (named pipes, device files) to prevent:
    /// - Named pipe (FIFO): `metadata().len() == 0`, `read_to_string()` blocks
    ///   indefinitely waiting for a writer — process hangs.
    /// - Device files (`/dev/zero`, `/dev/urandom`): report len=0, `read_to_string()`
    ///   fills memory unboundedly.
    ///
    /// The function must check `metadata().is_file()` before attempting to read.
    #[cfg(unix)]
    mod rc_file_non_regular {

    #[test]
    fn read_rc_content_rejects_named_pipe() {
        use std::ffi::CString;
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("fake_rc.sh");
        let path_c = CString::new(pipe.to_str().unwrap()).unwrap();
        unsafe { libc::mkfifo(path_c.as_ptr(), 0o600) };
        let content = crate::util::prompt::read_rc_content(&pipe);
        assert_eq!(
            content, "",
            "read_rc_content must return empty string for a named pipe (FIFO), not block"
        );
    }

    #[test]
    #[cfg(unix)]
    fn read_rc_content_rejects_dev_zero() {
        let path = std::path::Path::new("/dev/zero");
        let content = crate::util::prompt::read_rc_content(path);
        assert_eq!(
            content, "",
            "read_rc_content must return empty string for /dev/zero (device file)"
        );
    }

    } // mod rc_file_non_regular

    /// Pin the `AppContext` builders' contract: the precache
    /// fingerprint is stable for the same inputs, a built context
    /// finds the precache written for its shell, the strict builder
    /// fails on a missing config and the graceful one survives it.
    mod app_context {
        use super::*;
        use std::io::Write;

        fn write_minimal_config(toml: &str) -> tempfile::NamedTempFile {
            let mut f = tempfile::NamedTempFile::new().unwrap();
            f.write_all(toml.as_bytes()).unwrap();
            f.flush().unwrap();
            f
        }

        #[test]
        #[cfg_attr(windows, serial_test::serial(env_path))]
        fn precache_fingerprint_is_same_for_identical_args() {
            // The fingerprint depends on $PATH (via
            // `compute_precache_fingerprint`). The Windows-only
            // `make_command_exists_finds_user_path_binary_…` test
            // also mutates $PATH; without the `serial` attribute on
            // both, the two can interleave on a multi-threaded test
            // runner and the fingerprints diverge. Linux has no
            // equivalent mutator so the gating is Windows-only.
            let cfg = write_minimal_config("version = 1\n");
            let a = compute_precache_fingerprint(cfg.path(), "bash");
            let b = compute_precache_fingerprint(cfg.path(), "bash");
            assert_eq!(
                a, b,
                "the same inputs must produce the same fingerprint, \
                 otherwise precache hits would alternate between calls"
            );
        }

        /// A command name that is on no PATH, so `command_exists`
        /// reports it only when it reads the precache.
        const PRECACHE_PROBE: &str = "runex-precache-probe-not-on-path";

        /// Run `build` with `RUNEX_CMD_CACHE_V1` holding a precache
        /// keyed on `shell` for `config` that lists `PRECACHE_PROBE`,
        /// and clear the variable before returning.
        ///
        /// Callers hold the `precache_env` lock: only they set this
        /// variable. The other tests in this process that build a
        /// context build it for bash, while every caller here keys
        /// on pwsh, and the shell name is part of the fingerprint.
        fn with_pwsh_precache<T>(config: &Path, build: impl FnOnce() -> T) -> T {
            let fingerprint = compute_precache_fingerprint(config, "pwsh");
            let json = format!(
                r#"{{"v":1,"fingerprint":"{fingerprint}","commands":{{"{PRECACHE_PROBE}":true}}}}"#
            );
            // SAFETY: see the lock and the shells named above.
            unsafe { std::env::set_var(crate::app::precache::CACHE_ENV_VAR, &json) };
            let built = build();
            unsafe { std::env::remove_var(crate::app::precache::CACHE_ENV_VAR) };
            built
        }

        /// `runex precache --shell pwsh` keys the cache on the
        /// lowercase shell name; a context built for `pwsh` must
        /// derive the same key, or every precache lookup misses and
        /// each keystroke falls back to a live PATH search.
        #[test]
        #[cfg_attr(windows, serial_test::serial(env_path, precache_env))]
        #[cfg_attr(not(windows), serial_test::serial(precache_env))]
        fn build_finds_the_precache_written_for_its_shell() {
            let cfg = write_minimal_config("version = 1\n");
            let ctx = with_pwsh_precache(cfg.path(), || {
                AppContext::build(Some(cfg.path()), Some("pwsh"), None, true)
            });
            let ctx = ctx.expect("build must succeed for a valid config");
            assert!(
                (ctx.command_exists)(PRECACHE_PROBE),
                "a context built for pwsh must read the precache keyed on \"pwsh\""
            );
        }

        /// `hook` builds its context with `build_optional`, which
        /// derives the key on its own path; it must match the one
        /// `runex precache --shell pwsh` wrote.
        #[test]
        #[cfg_attr(windows, serial_test::serial(env_path, precache_env))]
        #[cfg_attr(not(windows), serial_test::serial(precache_env))]
        fn build_optional_finds_the_precache_written_for_its_shell() {
            let cfg = write_minimal_config("version = 1\n");
            let ctx = with_pwsh_precache(cfg.path(), || {
                AppContext::build_optional(Some(cfg.path()), Some("pwsh"), None, true)
            });
            assert!(
                (ctx.command_exists)(PRECACHE_PROBE),
                "a graceful context built for pwsh must read the precache keyed on \"pwsh\""
            );
        }

        #[test]
        fn build_optional_returns_none_config_when_path_missing() {
            let nonexistent = std::path::Path::new("/nonexistent/runex/config.toml");
            let ctx = AppContext::build_optional(Some(nonexistent), Some("bash"), None, true);
            assert!(
                ctx.config.is_none(),
                "build_optional must return None config (not an Err) when the file is missing — \
                 hook depends on this so it can fall back to InsertSpace"
            );
        }

        #[test]
        fn build_fails_when_config_path_missing() {
            let nonexistent = std::path::Path::new("/nonexistent/runex/config.toml");
            let result = AppContext::build(Some(nonexistent), Some("bash"), None, true);
            assert!(
                result.is_err(),
                "build (non-graceful) must Err on missing config — \
                 which/expand depend on this to surface the error"
            );
        }
    }

    /// A validation failure in a handler returns
    /// `Ok(CmdOutcome::ExitCode(1))` instead of calling
    /// `std::process::exit(1)`, so it is testable from inside the
    /// process without bringing the test process down with it.
    ///
    /// These tests pin that contract for `cmd::which::handle` and
    /// `cmd::expand::handle` on over-long tokens, and for
    /// `cmd::export::validate_bin` on invalid bin strings.
    mod handler_outcomes {
        use super::*;
        use crate::domain::model::Config;

        fn over_long_token() -> String {
            // MAX_TOKEN_BYTES is 1_024; 1025 trips the guard with
            // exactly one byte of slack.
            "a".repeat(MAX_TOKEN_BYTES + 1)
        }

        fn never_exists(_: &str) -> bool {
            false
        }

        #[test]
        fn handle_which_over_long_token_returns_exit_code_1() {
            let cfg = Config {
                version: 1,
                keybind: Default::default(),
                precache: Default::default(),
                abbr: Vec::new(),
            };
            let outcome = cmd::which::handle(
                over_long_token(),
                &cfg,
                Shell::Bash,
                &never_exists,
                false,
                false,
            )
            .expect("cmd::which::handle must return Ok, not Err, for an over-long token");
            assert_eq!(outcome, CmdOutcome::ExitCode(1));
        }

        #[test]
        fn handle_expand_over_long_token_returns_exit_code_1() {
            let cfg = Config {
                version: 1,
                keybind: Default::default(),
                precache: Default::default(),
                abbr: Vec::new(),
            };
            let outcome = cmd::expand::handle(
                over_long_token(),
                &cfg,
                Shell::Bash,
                &never_exists,
                false,
                false,
            )
            .expect("cmd::expand::handle must return Ok, not Err, for an over-long token");
            assert_eq!(outcome, CmdOutcome::ExitCode(1));
        }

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

    /// The command-line surface users read about: every argument and
    /// subcommand has help text, and every `runex ...` line a document
    /// shows in a code block parses.
    mod cli_surface {
        use super::*;
        use clap::CommandFactory;

        fn missing_help(cmd: &clap::Command, path: &str, out: &mut Vec<String>) {
            for arg in cmd.get_arguments() {
                let id = arg.get_id().as_str();
                if id == "help" || id == "version" {
                    continue;
                }
                if arg.get_help().is_none_or(|h| h.to_string().trim().is_empty()) {
                    let name = arg.get_long().map_or_else(|| id.to_string(), |l| format!("--{l}"));
                    out.push(format!("{path} {name}"));
                }
            }
            for sub in cmd.get_subcommands().filter(|s| s.get_name() != "help") {
                let sub_path = format!("{path} {}", sub.get_name());
                if sub.get_about().is_none_or(|a| a.to_string().trim().is_empty()) {
                    out.push(format!("{sub_path} (no about)"));
                }
                missing_help(sub, &sub_path, out);
            }
        }

        #[test]
        fn every_argument_and_subcommand_has_help() {
            let mut missing = Vec::new();
            missing_help(&Cli::command(), "runex", &mut missing);
            assert!(missing.is_empty(), "no help text for:\n{}", missing.join("\n"));
        }

        /// `README.md`, `runex/README.md` and every Markdown file directly
        /// in `docs/`, as paths from the repository root.
        fn documents(root: &std::path::Path) -> Vec<String> {
            let mut docs = vec!["README.md".to_string(), "runex/README.md".to_string()];
            for entry in std::fs::read_dir(root.join("docs")).unwrap() {
                let name = entry.unwrap().file_name().into_string().unwrap();
                if name.ends_with(".md") {
                    docs.push(format!("docs/{name}"));
                }
            }
            docs.sort();
            docs
        }

        /// Whether `rest`, the text from an unquoted position of a
        /// documented line on, is past the command: a shell operator, a
        /// redirect, a comment, or a description column.
        fn command_ends(rest: &str) -> bool {
            ["|", ";", "&&", ">", "2>", " # ", "   "].iter().any(|end| rest.starts_with(end))
        }

        /// The words of a documented command line: the prompt and what
        /// follows the command removed, placeholders filled in.
        fn command_words(line: &str) -> Option<Vec<String>> {
            let line = line.trim().trim_start_matches("$ ").trim_start_matches("> ");
            if !line.starts_with("runex ") && line != "runex" {
                return None;
            }
            let placeholder = regex_lite::Regex::new(r"<[^>]+>").unwrap();
            let line = placeholder.replace_all(line, "1");
            let mut words = Vec::new();
            let mut current = String::new();
            let mut quoted = false;
            let mut quote: Option<char> = None;
            // The added space ends the last word.
            let line = format!("{line} ");
            for (i, c) in line.char_indices() {
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), c) => current.push(c),
                    (None, '"' | '\'') => (quote, quoted) = (Some(c), true),
                    (None, c) => {
                        let ends = command_ends(&line[i..]);
                        if ends || c.is_whitespace() {
                            // `[shell]` marks an optional argument; the
                            // line parses without it.
                            let optional = !quoted && current.starts_with('[') && current.ends_with(']');
                            if (quoted || !current.is_empty()) && !optional {
                                words.push(std::mem::take(&mut current));
                            }
                            current.clear();
                            quoted = false;
                        } else {
                            current.push(c);
                        }
                        if ends {
                            break;
                        }
                    }
                }
            }
            Some(words)
        }

        #[test]
        fn every_documented_command_line_parses() {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
            let mut problems = Vec::new();
            for doc in documents(root) {
                let src = std::fs::read_to_string(root.join(&doc)).unwrap();
                // `Some(true)` inside a code block, `Some(false)` inside
                // a `text` block, which holds a diagram, not commands.
                let mut block: Option<bool> = None;
                for (i, line) in src.lines().enumerate() {
                    let t = line.trim_start();
                    if let Some(info) = t.strip_prefix("```") {
                        block = match block {
                            None => Some(info.trim() != "text"),
                            Some(_) => None,
                        };
                        continue;
                    }
                    let Some(words) = (block == Some(true)).then(|| command_words(line)).flatten() else {
                        continue;
                    };
                    if let Err(e) = Cli::try_parse_from(&words)
                        && !matches!(e.kind(), clap::error::ErrorKind::DisplayHelp)
                    {
                        let first = e.to_string().lines().next().unwrap_or("").to_string();
                        problems.push(format!("{doc}:{}: `{}`: {first}", i + 1, words.join(" ")));
                    }
                }
            }
            assert!(problems.is_empty(), "documented commands that do not parse:\n{}", problems.join("\n"));
        }

        #[test]
        fn command_words_drop_what_is_not_the_command() {
            assert_eq!(
                command_words("$ runex add gst \"git status\"   # add a rule"),
                Some(vec!["runex".into(), "add".into(), "gst".into(), "git status".into()])
            );
            assert_eq!(
                command_words("runex init [shell]               Create config"),
                Some(vec!["runex".into(), "init".into()])
            );
            assert_eq!(
                command_words("runex expand --token <token> | less"),
                Some(vec!["runex".into(), "expand".into(), "--token".into(), "1".into()])
            );
            assert_eq!(command_words("eval \"$(runex export bash)\""), None);
        }

        #[test]
        fn command_words_keep_what_is_quoted() {
            assert_eq!(
                command_words("runex add gl \"git log | head\" --when git 2> err"),
                Some(vec![
                    "runex".into(),
                    "add".into(),
                    "gl".into(),
                    "git log | head".into(),
                    "--when".into(),
                    "git".into()
                ])
            );
            assert_eq!(
                command_words("runex add x '[a]   # b'"),
                Some(vec!["runex".into(), "add".into(), "x".into(), "[a]   # b".into()])
            );
        }
    }
}
