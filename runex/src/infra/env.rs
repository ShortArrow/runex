//! Test-injectable environment façade.
//!
//! Several modules in this crate need to know "where is the user's
//! home directory" or "what is `$XDG_CONFIG_HOME`" to compute paths
//! like `~/.bashrc`, `~/.config/runex/config.toml`, or
//! `~/AppData/Local/clink/runex.lua`. The natural answers come from
//! [`dirs::home_dir`] and [`std::env::var`] respectively. Both of
//! those are *process-global*: tests cannot give a single function
//! call a different `$HOME` without mutating the env (which races
//! against parallel tests) or relying on `dirs`'s platform-specific
//! fallback chain (which on Windows ignores `$HOME` entirely and
//! consults the Known Folders API).
//!
//! `HomeDirResolver` factors those two lookups into a trait so
//! tests can pass an in-memory implementation without touching
//! process state. Production code uses [`SystemHomeDir`], a
//! zero-sized adapter over `dirs` + `std::env`. Tests use
//! [`EnvHomeDir`] which closes over a `Fn(&str) -> Option<String>`
//! and resolves `home_dir` from `$HOME` (or `$USERPROFILE` on
//! Windows) inside the closure.
//!
//! ## Layering
//!
//! `infra → domain` only. The trait + resolvers live in `infra`
//! because they're filesystem/env adapters; the things they hand
//! back (path arithmetic, `Shell` enum) are pure domain types.
//! Both `app` (e.g. `app::init` for the next-steps blurb) and
//! `cmd` (`cmd::init::handle` propagation) consume the resolver,
//! so it has to be reachable from above.

use std::path::PathBuf;

/// Look up the user's home directory and arbitrary environment
/// variables. The two lookups are bundled in one trait because every
/// caller in this crate that wants one wants the other (config-
/// home resolution starts from `$XDG_CONFIG_HOME` and falls back to
/// `home_dir().join(".config")`, etc.).
pub(crate) trait HomeDirResolver: Send + Sync {
    /// The user's home directory. `None` when the platform cannot
    /// determine one (extremely rare in practice — empty `$HOME`
    /// with no `dirs` fallback). Callers that can't recover from
    /// `None` should fail rather than guess.
    fn home_dir(&self) -> Option<PathBuf>;

    /// Read an environment variable. Returns `None` for both
    /// "unset" and "set but empty" because every caller in this
    /// crate treats them the same way (the `xdg_config_home` chain
    /// rejects empty strings explicitly).
    fn env_var(&self, name: &str) -> Option<String>;
}

/// Production resolver. Defers to [`dirs::home_dir`] and
/// [`std::env::var`].
///
/// Zero-sized; `&SystemHomeDir` is a fine default for any function
/// that takes `&dyn HomeDirResolver`.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SystemHomeDir;

impl HomeDirResolver for SystemHomeDir {
    fn home_dir(&self) -> Option<PathBuf> {
        dirs::home_dir()
    }

    fn env_var(&self, name: &str) -> Option<String> {
        match std::env::var(name) {
            Ok(v) if !v.is_empty() => Some(v),
            _ => None,
        }
    }
}

/// Test resolver. Delegates every lookup to a closure.
///
/// `home_dir()` returns the result of `env("HOME")` first, falling
/// back to `env("USERPROFILE")` for Windows-style overrides. If
/// neither is set the closure decides — most tests preset both.
///
/// Constructed by `EnvHomeDir::new(|name| match name { ... })`. The
/// closure is `Send + Sync` so `&dyn HomeDirResolver` can cross
/// thread boundaries (none of the in-crate callers spawn threads).
///
/// `#[allow(dead_code)]` because every concrete construction is
/// inside a `#[cfg(test)] mod` (the inline tests in `cmd::init`,
/// `app::init`, `infra::env`, `infra::config_store`). The
/// production code path always passes [`SystemHomeDir`]; the resolver
/// trait abstracts both so the same code reaches both.
#[allow(dead_code)]
pub(crate) struct EnvHomeDir<F>
where
    F: Fn(&str) -> Option<String> + Send + Sync,
{
    lookup: F,
}

impl<F> EnvHomeDir<F>
where
    F: Fn(&str) -> Option<String> + Send + Sync,
{
    /// Test-only ctor. See the struct docstring for the rationale on
    /// `#[allow(dead_code)]`.
    #[allow(dead_code)]
    pub(crate) fn new(lookup: F) -> Self {
        Self { lookup }
    }
}

impl<F> HomeDirResolver for EnvHomeDir<F>
where
    F: Fn(&str) -> Option<String> + Send + Sync,
{
    fn home_dir(&self) -> Option<PathBuf> {
        // Prefer $HOME (Unix and Windows-with-Git-Bash). Fall back
        // to $USERPROFILE for Windows-native callers. Both treated
        // as "unset" if empty (matches SystemHomeDir).
        self.env_var("HOME")
            .or_else(|| self.env_var("USERPROFILE"))
            .map(PathBuf::from)
    }

    fn env_var(&self, name: &str) -> Option<String> {
        match (self.lookup)(name) {
            Some(v) if !v.is_empty() => Some(v),
            _ => None,
        }
    }
}

// ─── filesystem-shape resolvers ─────────────────────────────────────
//
// These three live here (not in `app::init` / `app::config`) because
// they are pure path arithmetic over the `HomeDirResolver` trait,
// with no Config or other app-layer concerns. Keeping them in
// `infra` lets `infra::integration_check` resolve rcfile paths
// without reaching into `app::init`.

use crate::domain::shell::Shell;

/// `XDG_CONFIG_HOME` if set, else `~/.config`.
///
/// `xdg_config_home_with` is the resolver-injectable variant; the
/// non-`_with` shorthand at the call site is `infra::env::
/// xdg_config_home_with(&SystemHomeDir)`.
pub(crate) fn xdg_config_home_with(env: &dyn HomeDirResolver) -> Option<PathBuf> {
    if let Some(p) = env.env_var("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(p));
    }
    env.home_dir().map(|h| h.join(".config"))
}

/// `XDG_CACHE_HOME` if set, else `~/.cache` on Linux/macOS,
/// `%LOCALAPPDATA%` on Windows. This is where the static
/// shell-integration cache files live (`<cache>/runex/integration.<ext>`).
/// XDG fallback semantics match the spec; Windows fallback follows
/// the `dirs` crate's `cache_dir()` convention but is reimplemented
/// here so the resolver is the only env touchpoint (= testable).
pub(crate) fn xdg_cache_home_with(env: &dyn HomeDirResolver) -> Option<PathBuf> {
    if let Some(p) = env.env_var("XDG_CACHE_HOME") {
        return Some(PathBuf::from(p));
    }
    if cfg!(windows)
        && let Some(p) = env.env_var("LOCALAPPDATA") {
            return Some(PathBuf::from(p));
        }
    env.home_dir().map(|h| {
        if cfg!(windows) {
            h.join("AppData").join("Local")
        } else {
            h.join(".cache")
        }
    })
}

/// The rc file path for a given shell (best-effort; may not exist
/// yet). For PowerShell, `$PROFILE` is a runtime variable and cannot
/// be resolved statically, so the conventional filesystem path is
/// used instead.
///
/// Production callers want the system home directory — pass
/// `&SystemHomeDir`. Tests should pass an [`EnvHomeDir`] resolver
/// for hermetic runs (no process-env mutation, no platform fallback
/// chain).
pub(crate) fn rc_file_for(shell: Shell, env: &dyn HomeDirResolver) -> Option<PathBuf> {
    let home = env.home_dir()?;
    match shell {
        Shell::Bash => Some(home.join(".bashrc")),
        Shell::Zsh => Some(home.join(".zshrc")),
        Shell::Pwsh => {
            let base = if cfg!(windows) {
                home.join("Documents").join("PowerShell")
            } else {
                home.join(".config").join("powershell")
            };
            Some(base.join("Microsoft.PowerShell_profile.ps1"))
        }
        Shell::Nu => nu_config_dir_on(NuHostOs::current(), env).map(|dir| dir.join("env.nu")),
        Shell::Clink => None,
    }
}

/// The operating systems nushell gives different default config
/// directories. A value rather than `cfg!` so every default can be
/// tested on any host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NuHostOs {
    Windows,
    MacOs,
    Other,
}

impl NuHostOs {
    pub(crate) fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}

/// The directory nushell reads `env.nu` and `config.nu` from
/// (`$nu.default-config-dir`), by nushell's own rule:
/// `$XDG_CONFIG_HOME/nushell` when the variable holds an absolute
/// path, else `nushell` under the platform's config directory —
/// `%APPDATA%` on Windows, `~/Library/Application Support` on macOS,
/// `~/.config` elsewhere. nushell reports a relative `XDG_CONFIG_HOME`
/// as invalid and uses the default.
pub(crate) fn nu_config_dir_on(os: NuHostOs, env: &dyn HomeDirResolver) -> Option<PathBuf> {
    if let Some(xdg) = env.env_var("XDG_CONFIG_HOME").map(PathBuf::from)
        && xdg.is_absolute()
    {
        return Some(xdg.join("nushell"));
    }
    let base = match os {
        NuHostOs::Windows => match env.env_var("APPDATA") {
            Some(appdata) => PathBuf::from(appdata),
            None => env.home_dir()?.join("AppData").join("Roaming"),
        },
        NuHostOs::MacOs => env.home_dir()?.join("Library").join("Application Support"),
        NuHostOs::Other => env.home_dir()?.join(".config"),
    };
    Some(base.join("nushell"))
}

/// Where runex up to 0.1.21 wrote the nu integration lines:
/// `nushell/env.nu` under `XDG_CONFIG_HOME` whatever it held, else
/// under `~/.config`. nushell does not read that file on Windows or
/// macOS unless `XDG_CONFIG_HOME` points there, so doctor looks here
/// for lines a past `runex init nu` left behind.
pub(crate) fn former_nu_env_file_with(env: &dyn HomeDirResolver) -> Option<PathBuf> {
    xdg_config_home_with(env).map(|cfg| cfg.join("nushell").join("env.nu"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn map_resolver(map: HashMap<&'static str, &'static str>) -> EnvHomeDir<impl Fn(&str) -> Option<String> + Send + Sync> {
        let owned: HashMap<String, String> = map
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        EnvHomeDir::new(move |name| owned.get(name).cloned())
    }

    #[test]
    fn env_home_dir_prefers_home_over_userprofile() {
        let r = map_resolver(HashMap::from([
            ("HOME", "/home/test"),
            ("USERPROFILE", r"C:\Users\test"),
        ]));
        assert_eq!(r.home_dir(), Some(PathBuf::from("/home/test")));
    }

    #[test]
    fn env_home_dir_falls_back_to_userprofile_when_home_unset() {
        let r = map_resolver(HashMap::from([
            ("USERPROFILE", r"C:\Users\test"),
        ]));
        assert_eq!(r.home_dir(), Some(PathBuf::from(r"C:\Users\test")));
    }

    #[test]
    fn env_home_dir_returns_none_when_neither_set() {
        let r = map_resolver(HashMap::new());
        assert_eq!(r.home_dir(), None);
    }

    #[test]
    fn env_home_dir_treats_empty_string_as_unset() {
        let r = map_resolver(HashMap::from([("HOME", ""), ("USERPROFILE", "")]));
        assert_eq!(r.home_dir(), None);
        assert_eq!(r.env_var("HOME"), None);
    }

    #[test]
    fn env_home_dir_env_var_returns_value_when_set() {
        let r = map_resolver(HashMap::from([("XDG_CONFIG_HOME", "/etc/xdg")]));
        assert_eq!(r.env_var("XDG_CONFIG_HOME"), Some("/etc/xdg".to_string()));
    }

    /// Pin the resolver-injectable behaviour of
    /// `xdg_config_home_with` without touching process env state.
    mod xdg_config_home_with_tests {
        use super::*;
        use std::collections::HashMap;

        #[test]
        fn honours_env_var() {
            let owned: HashMap<String, String> = HashMap::from([
                ("XDG_CONFIG_HOME".to_string(), "/test/xdg".to_string()),
            ]);
            let env = EnvHomeDir::new(move |n| owned.get(n).cloned());
            assert_eq!(xdg_config_home_with(&env), Some(PathBuf::from("/test/xdg")));
        }

        #[test]
        fn falls_back_to_home_when_xdg_unset() {
            let owned: HashMap<String, String> = HashMap::from([
                ("HOME".to_string(), "/test/home".to_string()),
            ]);
            let env = EnvHomeDir::new(move |n| owned.get(n).cloned());
            assert_eq!(
                xdg_config_home_with(&env),
                Some(PathBuf::from("/test/home/.config"))
            );
        }

        #[test]
        fn returns_none_when_neither_set() {
            let env = EnvHomeDir::new(|_| -> Option<String> { None });
            assert_eq!(xdg_config_home_with(&env), None);
        }
    }

    /// `xdg_cache_home_with` locates the static integration cache
    /// files. Resolution order on
    /// non-Windows: `XDG_CACHE_HOME` → `~/.cache`. On Windows:
    /// `XDG_CACHE_HOME` → `LOCALAPPDATA` → `~/AppData/Local`.
    mod xdg_cache_home_with_tests {
        use super::*;
        use std::collections::HashMap;

        #[test]
        fn honours_xdg_cache_home_env() {
            let owned: HashMap<String, String> =
                HashMap::from([("XDG_CACHE_HOME".to_string(), "/test/xdgcache".to_string())]);
            let env = EnvHomeDir::new(move |n| owned.get(n).cloned());
            assert_eq!(xdg_cache_home_with(&env), Some(PathBuf::from("/test/xdgcache")));
        }

        #[test]
        #[cfg(not(windows))]
        fn falls_back_to_home_dotcache_on_unix() {
            let owned: HashMap<String, String> =
                HashMap::from([("HOME".to_string(), "/test/home".to_string())]);
            let env = EnvHomeDir::new(move |n| owned.get(n).cloned());
            assert_eq!(
                xdg_cache_home_with(&env),
                Some(PathBuf::from("/test/home/.cache"))
            );
        }

        #[test]
        #[cfg(windows)]
        fn honours_localappdata_on_windows() {
            let owned: HashMap<String, String> = HashMap::from([(
                "LOCALAPPDATA".to_string(),
                r"C:\Users\test\AppData\Local".to_string(),
            )]);
            let env = EnvHomeDir::new(move |n| owned.get(n).cloned());
            assert_eq!(
                xdg_cache_home_with(&env),
                Some(PathBuf::from(r"C:\Users\test\AppData\Local"))
            );
        }

        #[test]
        #[cfg(windows)]
        fn falls_back_to_home_appdata_local_on_windows() {
            let owned: HashMap<String, String> = HashMap::from([(
                "USERPROFILE".to_string(),
                r"C:\Users\test".to_string(),
            )]);
            let env = EnvHomeDir::new(move |n| owned.get(n).cloned());
            assert_eq!(
                xdg_cache_home_with(&env),
                Some(PathBuf::from(r"C:\Users\test\AppData\Local"))
            );
        }

        #[test]
        fn returns_none_when_no_signal() {
            let env = EnvHomeDir::new(|_| -> Option<String> { None });
            assert_eq!(xdg_cache_home_with(&env), None);
        }
    }

    mod rc_file_for_tests {
        use super::*;
        use std::collections::HashMap;

        fn map_env(map: HashMap<&'static str, &'static str>) -> EnvHomeDir<impl Fn(&str) -> Option<String> + Send + Sync> {
            let owned: HashMap<String, String> = map
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            EnvHomeDir::new(move |name| owned.get(name).cloned())
        }

        #[test]
        fn bash_uses_home_from_resolver() {
            let env = map_env(HashMap::from([("HOME", "/test/home")]));
            let p = rc_file_for(Shell::Bash, &env).expect("bash rcfile must resolve");
            assert_eq!(p, PathBuf::from("/test/home/.bashrc"));
        }

        #[test]
        fn zsh_uses_home_from_resolver() {
            let env = map_env(HashMap::from([("HOME", "/test/home")]));
            let p = rc_file_for(Shell::Zsh, &env).expect("zsh rcfile must resolve");
            assert_eq!(p, PathBuf::from("/test/home/.zshrc"));
        }

        /// A path the host treats as absolute, which is what nushell
        /// requires of `XDG_CONFIG_HOME`.
        const ABSOLUTE_XDG: &str = if cfg!(windows) { r"C:\test\xdg" } else { "/test/xdg" };

        #[test]
        fn nu_uses_an_absolute_xdg_config_home_on_every_platform() {
            for os in [NuHostOs::Windows, NuHostOs::MacOs, NuHostOs::Other] {
                let env = map_env(HashMap::from([
                    ("HOME", "/test/home"),
                    ("APPDATA", "/test/appdata"),
                    ("XDG_CONFIG_HOME", ABSOLUTE_XDG),
                ]));
                assert_eq!(
                    nu_config_dir_on(os, &env),
                    Some(PathBuf::from(ABSOLUTE_XDG).join("nushell")),
                    "{os:?}"
                );
            }
        }

        /// nushell reports a relative `XDG_CONFIG_HOME` as invalid and
        /// uses the platform default.
        #[test]
        fn nu_ignores_a_relative_xdg_config_home() {
            let env = map_env(HashMap::from([
                ("HOME", "/test/home"),
                ("XDG_CONFIG_HOME", "relative/xdg"),
            ]));
            assert_eq!(
                nu_config_dir_on(NuHostOs::Other, &env),
                Some(PathBuf::from("/test/home/.config/nushell"))
            );
        }

        #[test]
        fn nu_default_on_windows_is_appdata() {
            let env = map_env(HashMap::from([
                ("USERPROFILE", "/test/home"),
                ("APPDATA", "/test/appdata"),
            ]));
            assert_eq!(
                nu_config_dir_on(NuHostOs::Windows, &env),
                Some(PathBuf::from("/test/appdata/nushell"))
            );
        }

        #[test]
        fn nu_default_on_windows_without_appdata_is_under_home() {
            let env = map_env(HashMap::from([("USERPROFILE", "/test/home")]));
            assert_eq!(
                nu_config_dir_on(NuHostOs::Windows, &env),
                Some(PathBuf::from("/test/home").join("AppData").join("Roaming").join("nushell"))
            );
        }

        #[test]
        fn nu_default_on_macos_is_application_support() {
            let env = map_env(HashMap::from([("HOME", "/test/home")]));
            assert_eq!(
                nu_config_dir_on(NuHostOs::MacOs, &env),
                Some(
                    PathBuf::from("/test/home")
                        .join("Library")
                        .join("Application Support")
                        .join("nushell")
                )
            );
        }

        #[test]
        fn nu_default_elsewhere_is_dot_config() {
            let env = map_env(HashMap::from([("HOME", "/test/home")]));
            assert_eq!(
                nu_config_dir_on(NuHostOs::Other, &env),
                Some(PathBuf::from("/test/home/.config/nushell"))
            );
        }

        #[test]
        fn nu_rcfile_is_env_nu_in_the_hosts_nu_config_dir() {
            let env = map_env(HashMap::from([
                ("HOME", "/test/home"),
                ("APPDATA", "/test/appdata"),
            ]));
            assert_eq!(
                rc_file_for(Shell::Nu, &env),
                nu_config_dir_on(NuHostOs::current(), &env).map(|d| d.join("env.nu"))
            );
        }

        /// Where runex up to 0.1.21 wrote the nu lines: under
        /// `XDG_CONFIG_HOME` whatever it held, else `~/.config`.
        #[test]
        fn former_nu_env_file_ignores_the_platform() {
            let env = map_env(HashMap::from([
                ("HOME", "/test/home"),
                ("APPDATA", "/test/appdata"),
            ]));
            assert_eq!(
                former_nu_env_file_with(&env),
                Some(PathBuf::from("/test/home/.config/nushell/env.nu"))
            );
            let env = map_env(HashMap::from([
                ("HOME", "/test/home"),
                ("XDG_CONFIG_HOME", "relative/xdg"),
            ]));
            assert_eq!(
                former_nu_env_file_with(&env),
                Some(PathBuf::from("relative/xdg/nushell/env.nu"))
            );
        }

        #[test]
        fn clink_returns_none_regardless_of_resolver() {
            let env = map_env(HashMap::from([("HOME", "/test/home")]));
            assert_eq!(rc_file_for(Shell::Clink, &env), None);
        }

        #[test]
        fn returns_none_when_resolver_has_no_home() {
            let env = map_env(HashMap::new());
            assert_eq!(rc_file_for(Shell::Bash, &env), None);
            assert_eq!(rc_file_for(Shell::Zsh, &env), None);
        }

        /// Production-resolver smoke test: on any platform, the bash
        /// rcfile name must be `.bashrc`. We don't assert the parent
        /// directory (it's whatever `dirs::home_dir()` returns —
        /// platform-specific) but the leaf name is invariant.
        #[test]
        fn bash_rc_path_ends_with_bashrc_under_system_resolver() {
            if let Some(path) = rc_file_for(Shell::Bash, &SystemHomeDir) {
                assert!(path.to_str().unwrap().ends_with(".bashrc"));
            }
        }
    }
}
