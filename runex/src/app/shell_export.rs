//! `runex export <shell>` script generation and the trigger /
//! self-insert resolution that drives it.
//!
//! Composes a shell-specific integration script by interpolating
//! the resolved `[keybind.trigger]` / `[keybind.self_insert]`
//! settings into the per-shell template under
//! `domain/templates/`. The pure quoting helpers
//! (`bash_quote_string`, `lua_quote_string`, `pwsh_quote_string`,
//! `nu_quote_string`) live in `domain::shell` and are reached
//! through that module here.
//!
//! `export_script` lives in `app`, not `domain::shell`, because it
//! takes a `&Config` and selects template fragments based on user
//! config, which is the shape of an app-layer use-case, not pure
//! quoting logic.

use crate::domain::model::{Config, TriggerKey};
use crate::domain::shell::{
    bash_quote_string, lua_quote_string, nu_quote_string, nu_quote_string_embedded,
    pwsh_quote_string, Shell,
};

fn trigger_for(shell: Shell, config: Option<&Config>) -> Option<TriggerKey> {
    let keybind = &config?.keybind;

    match shell {
        Shell::Bash => keybind.trigger.bash.or(keybind.trigger.default),
        Shell::Zsh => keybind.trigger.zsh.or(keybind.trigger.default),
        Shell::Pwsh => keybind.trigger.pwsh.or(keybind.trigger.default),
        Shell::Nu => keybind.trigger.nu.or(keybind.trigger.default),
        Shell::Clink => keybind.trigger.default,
    }
}

fn self_insert_for(shell: Shell, config: Option<&Config>) -> Option<TriggerKey> {
    let keybind = &config?.keybind;

    match shell {
        Shell::Bash => keybind.self_insert.bash.or(keybind.self_insert.default),
        Shell::Zsh => keybind.self_insert.zsh.or(keybind.self_insert.default),
        Shell::Pwsh => keybind.self_insert.pwsh.or(keybind.self_insert.default),
        Shell::Nu => keybind.self_insert.nu.or(keybind.self_insert.default),
        Shell::Clink => None,
    }
}

/// Resolve the paste-intercept chord for `shell`. Currently only nu
/// honours this; other shells always return None and `parse_config`
/// rejects configurations that try to set them.
fn paste_intercept_for(shell: Shell, config: Option<&Config>) -> Option<TriggerKey> {
    let keybind = &config?.keybind;
    match shell {
        Shell::Nu => keybind.paste_intercept.nu,
        _ => None,
    }
}

/// Common error message for `TriggerKey::CtrlV` reaching a chord
/// generator. CtrlV is intentionally exclusive to
/// `[keybind.paste_intercept]`; if it ever arrives here, the
/// validation layer let it through by mistake (`parse_config` should
/// have rejected it).
const CTRL_V_NOT_TRIGGER: &str =
    "CtrlV is paste-intercept only and must not be used as a trigger; \
     this is a bug — parse_config should have rejected the config";

/// The readline key sequence for `trigger`, or `None` for a key bash
/// cannot name: terminals send Shift+Space as a plain space.
fn bash_chord(trigger: TriggerKey) -> Option<&'static str> {
    match trigger {
        TriggerKey::Space => Some("\\x20"),
        TriggerKey::Tab => Some("\\C-i"),
        TriggerKey::AltSpace => Some("\\e "),
        TriggerKey::ShiftSpace => None,
        TriggerKey::CtrlV => unreachable!("{}", CTRL_V_NOT_TRIGGER),
    }
}

/// The zle key sequence for `trigger`, or `None` for a key zsh cannot
/// name (Shift+Space, as in bash).
fn zsh_chord(trigger: TriggerKey) -> Option<&'static str> {
    match trigger {
        TriggerKey::Space => Some(" "),
        TriggerKey::Tab => Some("^I"),
        TriggerKey::AltSpace => Some("^[ "),
        TriggerKey::ShiftSpace => None,
        TriggerKey::CtrlV => unreachable!("{}", CTRL_V_NOT_TRIGGER),
    }
}
fn pwsh_chord(trigger: TriggerKey) -> &'static str {
    match trigger {
        TriggerKey::Space => " ",
        TriggerKey::Tab => "Tab",
        TriggerKey::AltSpace => "Alt+Spacebar",
        TriggerKey::ShiftSpace => "Shift+Spacebar",
        TriggerKey::CtrlV => unreachable!("{}", CTRL_V_NOT_TRIGGER),
    }
}
fn nu_modifier(trigger: TriggerKey) -> &'static str {
    match trigger {
        TriggerKey::AltSpace => "alt",
        TriggerKey::ShiftSpace => "shift",
        TriggerKey::Space | TriggerKey::Tab => "none",
        TriggerKey::CtrlV => unreachable!("{}", CTRL_V_NOT_TRIGGER),
    }
}

fn nu_keycode(trigger: TriggerKey) -> &'static str {
    match trigger {
        TriggerKey::Space | TriggerKey::AltSpace | TriggerKey::ShiftSpace => "space",
        TriggerKey::Tab => "tab",
        TriggerKey::CtrlV => unreachable!("{}", CTRL_V_NOT_TRIGGER),
    }
}

/// The readline key sequence for `trigger`, or `None` for a key
/// clink cannot name (Shift+Space, as in bash).
fn clink_key_sequence(trigger: TriggerKey) -> Option<&'static str> {
    match trigger {
        TriggerKey::Space => Some(r#"" ""#),
        TriggerKey::Tab => Some(r#""\t""#),
        TriggerKey::AltSpace => Some(r#""\e ""#),
        TriggerKey::ShiftSpace => None,
        TriggerKey::CtrlV => unreachable!("{}", CTRL_V_NOT_TRIGGER),
    }
}

fn bash_bind_lines(trigger: Option<TriggerKey>) -> String {
    let mut lines = Vec::new();
    if let Some(chord) = trigger.and_then(bash_chord) {
        lines.push(format!(r#"bind -r "{chord}" 2>/dev/null || true"#));
        lines.push(format!("bind -x '\"{chord}\": __runex_expand'"));
    }
    lines.join("\n")
}

/// Generate the `bindkey` lines for zsh, removing the old binding before adding the new one.
/// Only the configured trigger key is touched; other keys are left as-is.
fn zsh_bind_lines(trigger: Option<TriggerKey>) -> String {
    let mut lines = Vec::new();
    if let Some(chord) = trigger.and_then(zsh_chord) {
        lines.push(format!(r#"bindkey -r "{chord}" 2>/dev/null"#));
        lines.push(format!(r#"bindkey "{chord}" __runex_expand"#));
    }
    lines.join("\n")
}

fn bash_self_insert_lines(self_insert: Option<TriggerKey>) -> String {
    match self_insert {
        Some(TriggerKey::AltSpace) => [
            r#"bind -r "\e " 2>/dev/null || true"#,
            r#"bind '"\e ": self-insert'"#,
        ]
        .join("\n"),
        _ => String::new(),
    }
}

fn zsh_self_insert_lines(self_insert: Option<TriggerKey>) -> String {
    match self_insert {
        Some(TriggerKey::AltSpace) => [
            r#"bindkey -r "^[ " 2>/dev/null"#,
            r#"bindkey "^[ " self-insert"#,
        ]
        .join("\n"),
        _ => String::new(),
    }
}

fn pwsh_register_lines(trigger: Option<TriggerKey>) -> String {
    let mut lines = Vec::new();
    if let Some(trigger) = trigger {
        lines.push(format!(
            "    __runex_register_expand_handler '{}'",
            pwsh_chord(trigger)
        ));
    }
    let mut vi_lines = Vec::new();
    if let Some(trigger) = trigger {
        vi_lines.push(format!(
            "        __runex_register_expand_handler '{}' Insert",
            pwsh_chord(trigger)
        ));
    }
    if !vi_lines.is_empty() {
        lines.push("    if ((Get-PSReadLineOption).EditMode -eq 'Vi') {".to_string());
        lines.extend(vi_lines);
        lines.push("    }".to_string());
    }
    lines.join("\n")
}

fn pwsh_self_insert_lines(self_insert: Option<TriggerKey>) -> String {
    match self_insert {
        Some(TriggerKey::ShiftSpace) => {
            "    Set-PSReadLineKeyHandler -Chord 'Shift+Spacebar' -Function SelfInsert"
                .to_string()
        }
        Some(TriggerKey::AltSpace) => {
            "    Set-PSReadLineKeyHandler -Chord 'Alt+Spacebar' -Function SelfInsert".to_string()
        }
        _ => String::new(),
    }
}

fn nu_bindings(trigger: Option<TriggerKey>, bin: &str) -> String {
    let mut blocks = Vec::new();
    if let Some(trigger) = trigger {
        blocks.push(
            include_str!("../domain/templates/nu_expand_binding.nu")
                .replace("{NU_BIN}", &nu_quote_string_embedded(bin))
                .replace("{NU_MODIFIER}", nu_modifier(trigger))
                .replace("{NU_KEYCODE}", nu_keycode(trigger)),
        );
    }
    blocks.join(" | append ")
}

/// Generate the Ctrl+V paste binding for nu when the user has set
/// `[keybind.paste_intercept] nu = "ctrl-v"`. The generated binding
/// reads the system clipboard via `^{bin} paste-clipboard` and
/// inserts the text via `commandline edit --insert`, bypassing the
/// per-keystroke abbreviation trigger entirely. Returns an empty
/// string when the paste-intercept binding is not configured.
///
/// Unlike `nu_bindings`, this does not pipe through `| append`:
/// the template fragment already includes the leading `| append`
/// pipe so it composes with the existing chain in `nu.nu`.
fn nu_paste_binding(paste_intercept: Option<TriggerKey>, bin: &str) -> String {
    match paste_intercept {
        Some(TriggerKey::CtrlV) => include_str!("../domain/templates/nu_paste_binding.nu")
            .replace("{NU_BIN}", &nu_quote_string_embedded(bin)),
        // Other variants are rejected by parse_config / first_keybind_error;
        // CtrlV is the only legal value for paste_intercept.nu.
        _ => String::new(),
    }
}

fn nu_self_insert_lines(self_insert: Option<TriggerKey>) -> String {
    let key = match self_insert {
        Some(TriggerKey::ShiftSpace) => Some(("shift", "space")),
        Some(TriggerKey::AltSpace) => Some(("alt", "space")),
        _ => None,
    };
    let Some((modifier, keycode)) = key else {
        return String::new();
    };
    include_str!("../domain/templates/nu_self_insert_binding.nu")
        .replace("{NU_SI_MODIFIER}", modifier)
        .replace("{NU_SI_KEYCODE}", keycode)
}

fn clink_binding(trigger: Option<TriggerKey>) -> String {
    let Some(key) = trigger.and_then(clink_key_sequence) else {
        return String::new();
    };
    [
        format!(
            r#"pcall(rl.setbinding, [[{key}]], [["luafunc:runex_expand"]], "emacs")"#,
            key = key
        ),
        format!(
            r#"pcall(rl.setbinding, [[{key}]], [["luafunc:runex_expand"]], "vi-insert")"#,
            key = key
        ),
    ]
    .join("\n")
}

/// Generate a shell integration script.
///
/// The template's per-shell binary placeholder (`{BASH_BIN}`,
/// `{ZSH_BIN}`, `{PWSH_BIN}`, `{CLINK_BIN}`, `{NU_BIN}`) is replaced
/// with `bin`, quoted for that shell.
pub(crate) fn export_script(shell: Shell, bin: &str, config: Option<&Config>) -> String {
    let template = match shell {
        Shell::Bash => include_str!("../domain/templates/bash.sh"),
        Shell::Zsh => include_str!("../domain/templates/zsh.zsh"),
        Shell::Pwsh => include_str!("../domain/templates/pwsh.ps1"),
        Shell::Clink => include_str!("../domain/templates/clink.lua"),
        Shell::Nu => include_str!("../domain/templates/nu.nu"),
    };
    let trigger = trigger_for(shell, config);
    let self_insert = self_insert_for(shell, config);
    let template = template.replace("\r\n", "\n");
    // Each shell's fragments are built only for that shell: a key one
    // shell can bind may have no chord in another (nu binds
    // Shift+Space, bash cannot).
    match shell {
        Shell::Bash => template
            .replace("{BASH_BIN}", &bash_quote_string(bin))
            .replace("{BASH_BIND_LINES}", &bash_bind_lines(trigger))
            .replace("{BASH_SELF_INSERT_LINES}", &bash_self_insert_lines(self_insert))
            .replace(
                "{BASH_CYG_DISPATCHER}",
                &config
                    .map(crate::app::bash_static_dispatcher::generate_cygwin_dispatcher)
                    .unwrap_or_default(),
            ),
        Shell::Zsh => template
            .replace("{ZSH_BIN}", &bash_quote_string(bin))
            .replace("{ZSH_BIND_LINES}", &zsh_bind_lines(trigger))
            .replace("{ZSH_SELF_INSERT_LINES}", &zsh_self_insert_lines(self_insert)),
        Shell::Clink => template
            .replace("{CLINK_BIN}", &lua_quote_string(bin))
            .replace("{CLINK_BINDING}", &clink_binding(trigger)),
        Shell::Pwsh => template
            .replace("{PWSH_BIN}", &pwsh_quote_string(bin))
            .replace("{PWSH_REGISTER_LINES}", &pwsh_register_lines(trigger))
            .replace("{PWSH_SELF_INSERT_LINES}", &pwsh_self_insert_lines(self_insert)),
        Shell::Nu => template
            .replace("{NU_BIN}", &nu_quote_string(bin))
            .replace("{NU_BINDINGS}", &nu_bindings(trigger, bin))
            .replace(
                "{NU_PASTE_BINDING}",
                &nu_paste_binding(paste_intercept_for(shell, config), bin),
            )
            .replace("{NU_SELF_INSERT_BINDINGS}", &nu_self_insert_lines(self_insert)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod script_generation {
        use super::*;

    #[test]
    fn export_script_contains_bin() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        for shell in [Shell::Bash, Shell::Zsh, Shell::Pwsh, Shell::Clink, Shell::Nu] {
            let script = export_script(shell, "my-runex", Some(&config));
            assert!(
                script.contains("my-runex"),
                "{shell:?} script must contain the bin name"
            );
        }
    }

    #[test]
    fn bash_script_has_bind() {
        let s = export_script(
            Shell::Bash,
            "runex",
            Some(&Config {
                version: 1,
                keybind: crate::domain::model::KeybindConfig {
                    trigger: crate::domain::model::PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    ..crate::domain::model::KeybindConfig::default()
                },
                precache: crate::domain::model::PrecacheConfig::default(),
                abbr: vec![],
            }),
        );
        // The bootstrap is a thin wrapper that calls
        // `runex hook --shell bash` at keypress time. It binds the
        // trigger key via `bind -x`, and the expansion logic lives
        // in the Rust binary — so there must be no inline `expand` call or
        // READLINE inspection in the template (the hook output handles both).
        assert!(s.contains("bind -x"), "bash bootstrap must use bind -x");
        assert!(
            s.contains("hook --shell bash"),
            "bash bootstrap must invoke `runex hook --shell bash`"
        );
        assert!(
            s.contains("'runex' hook --shell bash"),
            "bash bootstrap must quote the executable name"
        );
        assert!(!s.contains("{BASH_BIND_LINES}"), "bash script must resolve bind lines");
    }

    #[test]
    fn pwsh_script_has_psreadline() {
        let s = export_script(
            Shell::Pwsh,
            "runex",
            Some(&Config {
                version: 1,
                keybind: crate::domain::model::KeybindConfig {
                    trigger: crate::domain::model::PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    ..crate::domain::model::KeybindConfig::default()
                },
                precache: crate::domain::model::PrecacheConfig::default(),
                abbr: vec![],
            }),
        );
        assert!(s.contains("Set-PSReadLineKeyHandler"), "pwsh script must use PSReadLine");
        assert!(
            !s.contains("Set-PSReadLineKeyHandler -Chord 'Tab' -Function Complete"),
            "pwsh script must not clobber the user's Tab binding"
        );
        assert!(
            s.contains("'runex' @hookArgs") || s.contains("'runex' hook"),
            "pwsh bootstrap must invoke runex with hook args"
        );
        assert!(
            s.contains("hook"),
            "pwsh bootstrap must invoke `runex hook`"
        );
        assert!(!s.contains("{PWSH_REGISTER_LINES}"), "pwsh script must resolve register lines");
    }

    /// Neither PowerShell host passes a raw buffer through untouched:
    /// PowerShell rewrites a leading `~` in a native-command argument to
    /// `$HOME` (issue #18) and Windows PowerShell 5.1 re-splits an
    /// argument containing `"` (issue #35). The buffer therefore travels
    /// as hex of its UTF-8 bytes, joined to the option with `=` because
    /// 5.1 drops a separate empty argument.
    #[test]
    fn pwsh_script_passes_buffer_as_joined_line_hex_token() {
        let s = export_script(Shell::Pwsh, "runex", None);
        assert!(
            s.contains("\"--line-hex=$("),
            "pwsh bootstrap must pass the buffer as a joined --line-hex=<hex> token: {s}"
        );
        assert!(
            !s.contains("\"--line=$line\""),
            "pwsh bootstrap must not pass the buffer as raw text (5.1 re-splits it): {s}"
        );
        assert!(
            !s.contains("'--line', $line"),
            "pwsh bootstrap must not pass the buffer as a bare argument (tilde expansion): {s}"
        );
    }

    #[test]
    fn pwsh_script_has_paste_guard() {
        // The paste-detection reflection is the one piece of logic that has
        // to stay in the bootstrap — PSReadLine's `_queuedKeys` can only be
        // inspected from inside the PSReadLine process. Guard against it
        // being accidentally removed when the template is further trimmed.
        let s = export_script(
            Shell::Pwsh,
            "runex",
            Some(&Config {
                version: 1,
                keybind: crate::domain::model::KeybindConfig {
                    trigger: crate::domain::model::PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    ..crate::domain::model::KeybindConfig::default()
                },
                precache: crate::domain::model::PrecacheConfig::default(),
                abbr: vec![],
            }),
        );
        assert!(s.contains("__runex_queued_key_count"), "pwsh must retain paste guard helper");
        assert!(s.contains("_queuedKeys"), "pwsh must probe PSReadLine's _queuedKeys field");
        assert!(s.contains("--paste-pending"), "pwsh must forward paste state to `runex hook`");
    }

    #[test]
    fn zsh_script_has_zle_widget() {
        let s = export_script(
            Shell::Zsh,
            "runex",
            Some(&Config {
                version: 1,
                keybind: crate::domain::model::KeybindConfig {
                    trigger: crate::domain::model::PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    ..crate::domain::model::KeybindConfig::default()
                },
                precache: crate::domain::model::PrecacheConfig::default(),
                abbr: vec![],
            }),
        );
        assert!(s.contains("zle -N __runex_expand"), "zsh script must register a zle widget");
        assert!(s.contains(r#"bindkey " " __runex_expand"#), "zsh script must bind the trigger key");
        assert!(s.contains("LBUFFER"), "zsh script must inspect the text before the cursor");
        assert!(s.contains("RBUFFER"), "zsh script must inspect the text after the cursor");
        assert!(
            s.contains("'runex' hook --shell zsh"),
            "zsh bootstrap must invoke `runex hook --shell zsh`"
        );
    }

    #[test]
    fn clink_script_has_clink() {
        let s = export_script(
            Shell::Clink,
            "runex",
            Some(&Config {
                version: 1,
                keybind: crate::domain::model::KeybindConfig {
                    trigger: crate::domain::model::PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    ..crate::domain::model::KeybindConfig::default()
                },
                precache: crate::domain::model::PrecacheConfig::default(),
                abbr: vec![],
            }),
        );
        assert!(s.contains("clink"), "clink script must reference clink");
        assert!(s.contains("local RUNEX_BIN = \"runex\""), "clink script must quote the executable");
        assert!(
            s.contains("hook --shell clink"),
            "clink bootstrap must invoke `runex hook --shell clink`"
        );
        assert!(
            !s.contains("local RUNEX_KNOWN"),
            "clink bootstrap must not embed token lookup table (the lookup runs in `runex hook`)"
        );
        assert!(s.contains(r#"pcall(rl.setbinding, [[" "]], [["luafunc:runex_expand"]], "emacs")"#), "clink script must bind the trigger key in emacs mode");
        assert!(s.contains(r#"pcall(rl.setbinding, [[" "]], [["luafunc:runex_expand"]], "vi-insert")"#), "clink script must bind the trigger key in vi insert mode");
        assert!(s.contains("rl_buffer:getcursor()"), "clink script must inspect the cursor");
        assert!(!s.contains("clink.onfilterinput"), "clink script must not use onfilterinput for realtime expansion");
    }

    #[test]
    fn clink_script_uses_alt_space_sequence() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Clink, "runex", Some(&config));
        assert!(
            s.contains(r#"pcall(rl.setbinding, [["\e "]], [["luafunc:runex_expand"]], "emacs")"#),
            "clink script must use the alt-space sequence"
        );
    }

    #[test]
    fn nu_script_has_keybindings() {
        let s = export_script(
            Shell::Nu,
            "runex",
            Some(&Config {
                version: 1,
                keybind: crate::domain::model::KeybindConfig {
                    trigger: crate::domain::model::PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    ..crate::domain::model::KeybindConfig::default()
                },
                precache: crate::domain::model::PrecacheConfig::default(),
                abbr: vec![],
            }),
        );
        assert!(s.contains("keybindings"), "nu script must reference keybindings");
        assert!(s.contains("commandline get-cursor"), "nu script must inspect the cursor");
    }

    fn trigger_config(trigger: crate::domain::model::PerShellKey) -> Config {
        Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger,
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        }
    }

    #[test]
    fn pwsh_shift_space_trigger_binds_shift_spacebar() {
        let config = trigger_config(crate::domain::model::PerShellKey {
            pwsh: Some(TriggerKey::ShiftSpace),
            ..Default::default()
        });
        let s = export_script(Shell::Pwsh, "runex", Some(&config));
        assert!(
            s.contains("__runex_register_expand_handler 'Shift+Spacebar'"),
            "pwsh must bind the expand handler to Shift+Spacebar:\n{s}"
        );
    }

    /// bash, zsh and clink have no chord for Shift+Space; like a
    /// shift-space self_insert there, the trigger binds nothing and
    /// doctor warns.
    #[test]
    fn shift_space_trigger_binds_nothing_in_bash_zsh_and_clink() {
        let config = trigger_config(crate::domain::model::PerShellKey {
            default: Some(TriggerKey::ShiftSpace),
            ..Default::default()
        });
        let bash = export_script(Shell::Bash, "runex", Some(&config));
        assert!(!bash.contains("bind -x"), "bash must bind no trigger:\n{bash}");
        let zsh = export_script(Shell::Zsh, "runex", Some(&config));
        assert!(!zsh.contains("bindkey \""), "zsh must bind no trigger:\n{zsh}");
        let clink = export_script(Shell::Clink, "runex", Some(&config));
        assert!(!clink.contains("rl.setbinding"), "clink must bind no trigger:\n{clink}");
    }

    /// Text placed into one shell's script keeps another shell's
    /// placeholder literally; only the exported shell's placeholders
    /// are filled.
    #[test]
    fn another_shells_placeholder_in_bin_stays_literal() {
        for (shell, bin) in [
            (Shell::Bash, "x{ZSH_BIN}"),
            (Shell::Zsh, "x{PWSH_BIN}"),
            (Shell::Clink, "x{NU_BIN}"),
            (Shell::Pwsh, "x{NU_BIN}"),
        ] {
            let plain = export_script(shell, "runexbin", None);
            assert_eq!(
                export_script(shell, bin, None),
                plain.replace("runexbin", bin),
                "{shell:?} must place {bin:?} exactly where a plain bin goes"
            );
        }
    }

    #[test]
    fn nu_shift_space_trigger_exports_without_building_other_shells_chords() {
        let s = export_script(
            Shell::Nu,
            "runex",
            Some(&Config {
                version: 1,
                keybind: crate::domain::model::KeybindConfig {
                    trigger: crate::domain::model::PerShellKey {
                        default: Some(TriggerKey::Space),
                        nu: Some(TriggerKey::ShiftSpace),
                        ..Default::default()
                    },
                    ..crate::domain::model::KeybindConfig::default()
                },
                precache: crate::domain::model::PrecacheConfig::default(),
                abbr: vec![],
            }),
        );
        assert!(s.contains("modifier: shift"), "nu binding must use the shift modifier:\n{s}");
    }

    #[test]
    fn bash_script_uses_keybind_override() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    bash: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(s.contains("\\e "), "bash script must use the configured key chord");
    }

    /// A bin value that is itself a template placeholder (e.g. `{BASH_BIN}`) must not cause
    /// a second substitution pass. Quoting wraps it in single quotes, so `.replace()` never
    /// matches it as a placeholder.
    #[test]
    fn export_script_placeholder_bin_does_not_cause_second_order_substitution() {
        use crate::domain::model::{Config, KeybindConfig, TriggerKey};
        let config = Config {
            version: 1,
            keybind: KeybindConfig {
                trigger: crate::domain::model::PerShellKey { default: Some(TriggerKey::Space), ..Default::default() },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };

        let cases: &[(&str, Shell, &str)] = &[
            ("{BASH_BIN}", Shell::Bash, "'{BASH_BIN}'"),
            ("{ZSH_BIN}", Shell::Zsh, "'{ZSH_BIN}'"),
            ("{PWSH_BIN}", Shell::Pwsh, "'{PWSH_BIN}'"),
        ];
        for (placeholder, shell, expected_quoted) in cases {
            let s = export_script(*shell, placeholder, Some(&config));
            assert!(
                s.contains(expected_quoted),
                "bin={placeholder:?} for {shell:?} must appear as quoted literal {expected_quoted:?} in script"
            );
        }
    }

    /// `eval "$runex_debug_trap"` allows arbitrary code execution if bash-preexec or
    /// another framework installed a DEBUG trap with an attacker-controlled string.
    /// The script must NOT use eval to restore the trap.
    #[test]
    fn bash_script_does_not_eval_debug_trap() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey { default: Some(TriggerKey::Space), ..Default::default() },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(
            !s.contains("eval \"$runex_debug_trap\"") && !s.contains("eval '$runex_debug_trap'"),
            "bash script must not eval the captured debug trap: {s}"
        );
    }

    // ── Cygwin/MSYS (Git Bash) bake-mode dispatcher (issue #7) ─────────

    #[test]
    fn bash_script_includes_cyg_dispatcher_when_config_has_abbrs() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![crate::domain::model::Abbr {
                key: "gst".into(),
                expand: crate::domain::model::PerShellString::All("git status".into()),
                when_command_exists: None,
                number: None,
                match_kind: None,
            }],
        };
        let s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(
            s.contains("__runex_cyg_expand"),
            "bash script must define the cygwin bake dispatcher: {s}"
        );
        assert!(
            s.contains("\"gst\"$'\\037'\"git status\"$'\\037'\"\""),
            "bash script must bake the abbreviation table for the cygwin path: {s}"
        );
    }

    #[test]
    fn bash_script_omits_cyg_dispatcher_when_config_is_none() {
        // `runex export bash` passes no config when no config file
        // loads, and there is nothing to bake.
        let s = export_script(Shell::Bash, "runex", None);
        // The dispatcher block is empty — no bake-mode function definition
        // and no abbreviation table. The template still contains a
        // `case "${OSTYPE-}"` switch and a defensive `declare -F` probe,
        // but with no `__runex_cyg_expand` defined the probe falls through
        // to the exec path.
        assert!(
            !s.contains("__runex_cyg_expand() {"),
            "bash export without a config must not define the bake dispatcher function: {s}"
        );
        assert!(
            !s.contains("__runex_abbr_exact"),
            "bash export without a config must not bake the abbreviation table: {s}"
        );
    }

    #[test]
    fn bash_script_includes_ostype_dispatcher_switch() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(
            s.contains("case \"${OSTYPE-}\""),
            "bash script must dispatch on OSTYPE at source time: {s}"
        );
        assert!(
            s.contains("msys*|cygwin*"),
            "bash script must recognize msys/cygwin OSTYPE values: {s}"
        );
    }

    #[test]
    fn bash_script_keeps_legacy_exec_path_function_for_non_cygwin() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(
            s.contains("__runex_exec_expand"),
            "bash script must keep the legacy `runex hook` exec path: {s}"
        );
        assert!(
            s.contains("hook --shell bash"),
            "the exec path still invokes `runex hook`: {s}"
        );
    }

    #[test]
    fn legacy_exec_path_does_not_embed_known_tokens() {
        // The Linux/WSL exec path consults the abbreviation list at keypress
        // time by spawning `runex hook`, not by baking tokens into the
        // bootstrap — that's what keeps the exec path independent of user
        // key strings and avoids a whole class of injection concerns
        // (quoting gcm's key into a `case` arm).
        //
        // The cygwin/msys bake path *does* embed tokens in
        // `__runex_abbr_exact` by design (issue #7 workaround), so we
        // only assert here that the legacy bash single-quote form (`'gcm'`)
        // and the historical helper name are absent. The bake path uses
        // double quotes (`"gcm"`) inside an indexed array, which is
        // syntactically distinct.
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig::default(),
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![crate::domain::model::Abbr {
                key: "gcm".into(),
                expand: crate::domain::model::PerShellString::All("git commit -m".into()),
                when_command_exists: None,
                number: None,
                match_kind: None,
            }],
        };
        let s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(
            !s.contains("'gcm'"),
            "legacy exec path must not single-quote-embed tokens: {s}"
        );
        assert!(
            !s.contains("__runex_is_known_token"),
            "bash must not define `__runex_is_known_token`"
        );
    }

    #[test]
    fn pwsh_script_uses_global_keybind() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Tab),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Pwsh, "runex", Some(&config));
        assert!(
            s.contains("__runex_register_expand_handler 'Tab'"),
            "pwsh script must use the configured chord"
        );
    }

    #[test]
    fn pwsh_script_uses_spacebar_name_for_alt_space() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    pwsh: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Pwsh, "runex", Some(&config));
        assert!(
            s.contains("__runex_register_expand_handler 'Alt+Spacebar'"),
            "pwsh script must register Alt+Space using Spacebar"
        );
    }

    #[test]
    fn pwsh_script_does_not_embed_known_tokens() {
        // Same rationale as bash_script_does_not_embed_known_tokens: the
        // hook-based bootstrap consults the config at keypress time.
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig::default(),
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![crate::domain::model::Abbr {
                key: "gcm".into(),
                expand: crate::domain::model::PerShellString::All("git commit -m".into()),
                when_command_exists: None,
                number: None,
                match_kind: None,
            }],
        };
        let s = export_script(Shell::Pwsh, "runex", Some(&config));
        assert!(!s.contains("'gcm' { return $true }"), "pwsh must not embed tokens");
        assert!(!s.contains("__runex_is_known_token"), "pwsh must not define `__runex_is_known_token`");
    }

    #[test]
    fn no_keybinds_means_no_handlers() {
        let s = export_script(Shell::Bash, "runex", Some(&Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig::default(),
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        }));
        assert!(!s.contains("bind -x"), "bash script should not bind keys by default");
        assert!(!s.contains(r#"bind -r"#), "bash script should not remove keybinds when no trigger is configured");

        let s = export_script(Shell::Pwsh, "runex", Some(&Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig::default(),
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        }));
        assert!(
            !s.contains("__runex_register_expand_handler '"),
            "pwsh script should not register expand handlers by default"
        );
        assert!(
            !s.contains("Set-PSReadLineKeyHandler -Chord ' ' -Function SelfInsert"),
            "pwsh script should not clobber default key handlers when no trigger is configured"
        );

        let s = export_script(Shell::Clink, "runex", Some(&Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig::default(),
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        }));
        assert!(
            !s.contains("rl.setbinding("),
            "clink script should not register handlers by default"
        );
    }

    /// These tests verify that a bin value containing shell metacharacters does
    /// not break out of the quoted context it is embedded in.
    /// The dangerous case is a quote character that closes the surrounding literal
    /// and allows arbitrary code to follow on the same line.
    #[test]
    fn bin_single_quote_is_escaped_in_bash() {
        let s = export_script(Shell::Bash, "run'ex", None);
        assert!(s.contains(r"'run'\''ex'"), "bash: single quote must be escaped as '\\''");
    }

    #[test]
    fn bin_single_quote_is_escaped_in_zsh() {
        let s = export_script(Shell::Zsh, "run'ex", None);
        assert!(s.contains(r"'run'\''ex'"), "zsh: single quote must be escaped as '\\''");
    }

    #[test]
    fn bin_curly_single_quote_is_doubled_in_pwsh() {
        let s = export_script(Shell::Pwsh, "C:\\Users\\o\u{2019}neil\\runex.exe", None);
        assert!(s.contains("'C:\\Users\\o\u{2019}\u{2019}neil\\runex.exe'"), "{s}");
    }

    #[test]
    fn bin_single_quote_is_escaped_in_pwsh() {
        let s = export_script(Shell::Pwsh, "run'ex", None);
        assert!(s.contains("'run''ex'"), "pwsh: single quote must be doubled");
    }

    #[test]
    fn bin_double_quote_is_escaped_in_clink() {
        let s = export_script(Shell::Clink, r#"run"ex"#, None);
        assert!(s.contains(r#""run\"ex""#), "clink: double quote must be escaped");
    }

    #[test]
    fn bin_with_special_chars_is_safe_in_nu() {
        let s = export_script(Shell::Nu, "runex; echo INJECTED", None);
        // The bin value must appear only inside double quotes, never as a
        // naked command. `^"..."` runs the quoted external command literally.
        assert!(
            !s.contains("; echo INJECTED") || s.contains(r#"^"runex; echo INJECTED""#),
            "nu: bin value must be quoted; got:\n{s}"
        );
        // Paranoia: ensure no unquoted `echo INJECTED` appears at start of a line.
        for line in s.lines() {
            let trimmed = line.trim_start();
            assert!(
                !trimmed.starts_with("echo INJECTED"),
                "nu: unquoted injection detected: {line}"
            );
        }
    }

    /// In Nu, quoting a command name as `"runex"` makes it a string, not a command.
    /// The correct external-command syntax is `^"runex"` — the `^` forces external execution.
    /// Inside the `cmd: "..."` heredoc string, the quotes must be escaped: `^\"runex\"`.
    /// The `{NU_BIN}` placeholder is only emitted when a trigger keybind is configured.
    #[test]
    fn nu_bin_uses_caret_external_command_syntax() {
        use crate::domain::model::{Config, KeybindConfig, TriggerKey};
        let config = Config {
            version: 1,
            keybind: KeybindConfig {
                trigger: crate::domain::model::PerShellKey { default: Some(TriggerKey::Space), ..Default::default() },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Nu, "runex", Some(&config));
        assert!(
            s.contains("^\\\"runex\\\""),
            "nu: bin inside cmd string must use ^\\\"...\\\" syntax, got snippet: {:?}",
            s.lines().find(|l| l.contains("runex")).unwrap_or("<not found>")
        );
    }

    #[test]
    fn nu_bin_with_special_chars_uses_caret_syntax() {
        use crate::domain::model::{Config, KeybindConfig, TriggerKey};
        let config = Config {
            version: 1,
            keybind: KeybindConfig {
                trigger: crate::domain::model::PerShellKey { default: Some(TriggerKey::Space), ..Default::default() },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Nu, "my\"app", Some(&config));
        assert!(s.contains("^\\\"my\\\\\\\"app\\\""), "nu: special chars must be escaped in embedded context: {s}");
    }

    /// REGRESSION: `{NU_BIN}` is substituted inside a `cmd: "..."` double-quoted Nu string.
    /// If the substitution produces `^"runex"`, the `"` terminates the outer string → syntax error.
    /// The substitution must use `\"` (escaped) inside the cmd context: `^\"runex\"`.
    #[test]
    fn nu_bin_in_cmd_string_does_not_break_outer_quotes() {
        use crate::domain::model::{Config, KeybindConfig, TriggerKey};
        let config = Config {
            version: 1,
            keybind: KeybindConfig {
                trigger: crate::domain::model::PerShellKey { default: Some(TriggerKey::Space), ..Default::default() },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Nu, "runex", Some(&config));
        let cmd_start = s.find("cmd: \"").expect("cmd: block not found");
        let cmd_block = &s[cmd_start..];
        assert!(
            cmd_block.contains("^\\\"runex\\\""),
            "nu: bin inside cmd string must use ^\\\"...\\\" syntax (escaped quotes), got:\n{}",
            cmd_block.lines().find(|l| l.contains("runex")).unwrap_or("<not found>")
        );
    }

    } // mod script_generation
    mod regression_issues {
        use super::*;

    /// A `"` in bin must not terminate the shell double-quoted string inside `io.popen`.
    /// The fix is single-quote wrapping (with `'\''` for embedded single quotes).
    #[test]
    fn clink_script_double_quote_in_bin_does_not_inject_into_popen() {
        let s = export_script(Shell::Clink, "run\"ex", Some(&Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig::default(),
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        }));
        assert!(
            !s.contains(r#"'"' .. RUNEX_BIN .. '"'"#),
            "io.popen must not wrap RUNEX_BIN in shell double-quotes: {s}"
        );
    }

    #[test]
    fn clink_script_bin_with_double_quote_uses_single_quote_shell_wrapping() {
        let s = export_script(Shell::Clink, "run\"ex", Some(&Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig::default(),
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        }));
        assert!(
            s.contains("runex_shell_quote"),
            "clink script must use a shell-quoting helper for RUNEX_BIN in io.popen: {s}"
        );
    }


    /// Regression: cmd.exe (which Lua's `io.popen` invokes via `cmd /c
    /// <string>` on Windows) heuristically strips the *outermost* pair of
    /// double quotes when the string starts AND ends with `"`. The clink
    /// template therefore must wrap the entire io.popen command in an
    /// extra pair of `"` so the inner quoting around argv0 (which can
    /// contain spaces, e.g. `C:\Program Files\...`) and `--line "..."`
    /// survives. Without this, cmd reports `'... is not recognized as an
    /// internal or external command'` and the hook never executes.
    #[test]
    fn clink_io_popen_command_is_wrapped_in_extra_pair_of_quotes() {
        let s = export_script(Shell::Clink, "runex", None);
        assert!(
            s.contains("local cmd = '\"' .. runex_shell_quote(RUNEX_BIN)"),
            "clink script must prepend a literal '\"' before runex_shell_quote(RUNEX_BIN): {s}"
        );
        assert!(
            s.contains("' 2>&1\"'"),
            "clink script must append a literal '\"' after `2>&1`: {s}"
        );
    }

    /// cmd.exe's command line cannot carry arbitrary buffer text: `"`
    /// toggles its quote state with no escape available (issues #22,
    /// #23), and `%VAR%` / `!VAR!` expand even inside quotes. The clink
    /// template therefore sends the buffer hex-encoded and never embeds
    /// the raw line in the io.popen string.
    #[test]
    fn clink_script_sends_buffer_hex_encoded() {
        let s = export_script(Shell::Clink, "runex", None);
        assert!(
            s.contains("--line-hex ' .. runex_hex(line)"),
            "clink script must pass the buffer through --line-hex: {s}"
        );
        assert!(
            !s.contains("--line ' .. runex_shell_quote(line)"),
            "clink script must not embed the raw buffer in the cmd.exe string: {s}"
        );
    }

    /// Hex doubles the buffer and cmd.exe refuses a `cmd /c` string
    /// longer than 8158 characters (measured; the documented 8191
    /// counts the prefix cmd.exe itself adds), so the template must
    /// give up below that instead of handing cmd.exe a line it will
    /// reject. The constant is read back and compared as a number so
    /// a tighter margin never fails this pin and a looser one always
    /// does.
    #[test]
    fn clink_script_gives_up_before_cmd_exe_line_limit() {
        let s = export_script(Shell::Clink, "runex", None);
        let limit: usize = s
            .lines()
            .find_map(|l| l.strip_prefix("local CMD_LINE_MAX = "))
            .and_then(|v| v.trim().parse().ok())
            .expect("clink script must define CMD_LINE_MAX");
        assert!(
            limit <= 8158,
            "CMD_LINE_MAX must not exceed the measured cmd /c cap of 8158, got {limit}"
        );
        assert!(
            s.contains("if #cmd > CMD_LINE_MAX then return nil end"),
            "clink script must measure the assembled command against CMD_LINE_MAX: {s}"
        );
    }

    /// An empty buffer would make the template emit `--line-hex` with
    /// no value, which cmd.exe collapses into a clap error on every
    /// Space pressed at an empty prompt. The template must not spawn
    /// for an empty buffer at all.
    #[test]
    fn clink_script_does_not_spawn_for_an_empty_buffer() {
        let s = export_script(Shell::Clink, "runex", None);
        assert!(
            s.contains("if line == \"\" then return nil end"),
            "clink script must short-circuit the empty buffer before io.popen: {s}"
        );
    }

    /// `--bin` defaults to `current_exe()`, which on real installs can
    /// contain spaces (`C:\Program Files\...`, `C:\Users\John Doe\...`).
    /// Every shell's quote helper must embed the path verbatim inside
    /// its quoted form so the generated hook still resolves the binary.
    #[test]
    fn export_script_embeds_bin_path_with_spaces_quoted() {
        let bin = r"C:\Program Files\runex\runex.exe";
        for shell in [Shell::Bash, Shell::Zsh, Shell::Pwsh] {
            let s = export_script(shell, bin, None);
            assert!(
                s.contains(bin),
                "{shell:?} script must embed the space-containing bin path intact: {s}"
            );
        }
        // Clink embeds the path in a lua double-quoted literal, so the
        // backslashes appear escaped; the space must still survive.
        let s = export_script(Shell::Clink, bin, None);
        assert!(
            s.contains(&bin.replace('\\', r"\\")),
            "Clink script must embed the space-containing bin path lua-escaped: {s}"
        );
    }

    #[test]
    fn nu_quote_string_escapes_tab() {
        let s = nu_quote_string("run\tex");
        assert!(!s.contains('\t'), "nu_quote_string must escape tab: {s:?}");
        assert!(s.contains("\\t"), "expected \\t escape: {s:?}");
    }


    #[test]
    fn bash_quote_string_drops_unicode_line_separator() {
        let s = bash_quote_string("run\u{2028}ex");
        assert!(!s.contains('\u{2028}'), "bash_quote_string must drop U+2028: {s:?}");
    }

    #[test]
    fn pwsh_quote_string_drops_unicode_line_separator() {
        let s = pwsh_quote_string("run\u{2028}ex");
        assert!(!s.contains('\u{2028}'), "pwsh_quote_string must drop U+2028: {s:?}");
    }

    #[test]
    fn nu_quote_string_drops_unicode_line_separator() {
        let s = nu_quote_string("run\u{2028}ex");
        assert!(!s.contains('\u{2028}'), "nu_quote_string must drop U+2028: {s:?}");
    }


    #[test]
    fn nu_quote_string_drops_del() {
        let s = nu_quote_string("run\x7fex");
        assert!(!s.contains('\x7f'), "nu_quote_string must drop DEL (\\x7f): {s:?}");
    }

    #[test]
    fn nu_quote_string_escapes_dollar_sign() {
        let s = nu_quote_string("run$exenv");
        let raw_dollar = s
            .char_indices()
            .filter(|(_, c)| *c == '$')
            .any(|(i, _)| i == 0 || s.as_bytes()[i - 1] != b'\\');
        assert!(
            !raw_dollar,
            "nu_quote_string must escape '$' to prevent Nu variable interpolation: {s:?}"
        );
        assert!(s.contains("\\$"), "expected \\$ escape sequence in: {s:?}");
    }

    /// In the outer `cmd: "..."` Nu string, `\\$` means literal `\` + variable interpolation
    /// (unsafe). `nu_quote_string` emits `\$` for a literal `$`; when embedded, `\$` must
    /// become `\\\$` so the outer parser still sees `\$` (suppressed interpolation), not `\\$`.
    /// Verified by asserting every `$` byte is preceded by an odd number of backslashes.
    #[test]
    fn nu_quote_string_embedded_escapes_dollar_sign() {
        let s = nu_quote_string_embedded("run$exenv");
        let bytes = s.as_bytes();
        for i in 0..bytes.len() {
            if bytes[i] == b'$' {
                let mut preceding_backslashes = 0usize;
                let mut j = i;
                while j > 0 && bytes[j - 1] == b'\\' {
                    preceding_backslashes += 1;
                    j -= 1;
                }
                assert!(
                    preceding_backslashes % 2 == 1,
                    "nu_quote_string_embedded: '$' at byte {i} has {preceding_backslashes} preceding backslashes \
                     (even = Nu interpolation NOT suppressed). Full output: {s:?}"
                );
            }
        }
    }

    /// `\n`, `\r`, `\t` are escaped as two-character sequences; all other C0 control chars
    /// (`\x01`–`\x08`, `\x0b`, `\x0c`, `\x0e`–`\x1f`) are dropped entirely.
    #[test]
    fn nu_quote_string_drops_remaining_c0_control_chars() {
        let dangerous_c0: &[char] = &[
            '\x01', '\x02', '\x03', '\x04', '\x05', '\x06', '\x07',
            '\x08', '\x0b', '\x0c', '\x0e', '\x0f',
            '\x10', '\x11', '\x12', '\x13', '\x14', '\x15', '\x16', '\x17',
            '\x18', '\x19', '\x1a', '\x1b',
            '\x1c', '\x1d', '\x1e', '\x1f',
        ];
        for &ch in dangerous_c0 {
            let input = format!("run{}ex", ch);
            let s = nu_quote_string(&input);
            assert!(
                !s.contains(ch),
                "nu_quote_string must drop C0 control U+{:04X}: {s:?}",
                ch as u32
            );
        }
    }

    #[test]
    fn pwsh_self_insert_shift_space_when_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                self_insert: crate::domain::model::PerShellKey {
                    pwsh: Some(TriggerKey::ShiftSpace),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Pwsh, "runex", Some(&config));
        assert!(
            s.contains("Set-PSReadLineKeyHandler -Chord 'Shift+Spacebar' -Function SelfInsert"),
            "pwsh script must bind Shift+Spacebar to SelfInsert when self_insert = shift-space: {s}"
        );
    }

    #[test]
    fn pwsh_self_insert_alt_space_when_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                self_insert: crate::domain::model::PerShellKey {
                    pwsh: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Pwsh, "runex", Some(&config));
        assert!(
            s.contains("Set-PSReadLineKeyHandler -Chord 'Alt+Spacebar' -Function SelfInsert"),
            "pwsh script must bind Alt+Spacebar to SelfInsert when self_insert = alt-space: {s}"
        );
    }

    #[test]
    fn pwsh_no_self_insert_when_not_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Pwsh, "runex", Some(&config));
        assert!(
            !s.contains("SelfInsert"),
            "pwsh script must not bind SelfInsert when self_insert is not configured (even if trigger is Space): {s}"
        );
    }

    #[test]
    fn nu_self_insert_shift_space_when_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                self_insert: crate::domain::model::PerShellKey {
                    nu: Some(TriggerKey::ShiftSpace),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Nu, "runex", Some(&config));
        assert!(
            s.contains("runex_self_insert") && s.contains("modifier: shift") && s.contains("keycode: space"),
            "nu script must include shift+space self-insert binding when self_insert = shift-space: {s}"
        );
    }

    #[test]
    fn nu_self_insert_alt_space_when_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                self_insert: crate::domain::model::PerShellKey {
                    nu: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Nu, "runex", Some(&config));
        assert!(
            s.contains("runex_self_insert") && s.contains("modifier: alt") && s.contains("keycode: space"),
            "nu script must include alt+space self-insert binding when self_insert = alt-space: {s}"
        );
    }

    #[test]
    fn nu_no_self_insert_when_not_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Nu, "runex", Some(&config));
        assert!(
            !s.contains("insertchar"),
            "nu script must not contain insertchar append block when self_insert is not configured: {s}"
        );
    }

    #[test]
    fn bash_self_insert_alt_space_when_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                self_insert: crate::domain::model::PerShellKey {
                    bash: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(
            s.contains(r#"bind '"\e ": self-insert'"#),
            "bash script must bind Alt+Space to self-insert when self_insert = alt-space: {s}"
        );
    }

    #[test]
    fn bash_no_self_insert_when_not_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(
            !s.contains("self-insert"),
            "bash script must not contain self-insert when self_insert is not configured: {s}"
        );
    }

    #[test]
    fn zsh_self_insert_alt_space_when_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                self_insert: crate::domain::model::PerShellKey {
                    zsh: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Zsh, "runex", Some(&config));
        assert!(
            s.contains(r#"bindkey "^[ " self-insert"#),
            "zsh script must bind Alt+Space to self-insert when self_insert = alt-space: {s}"
        );
    }

    #[test]
    fn zsh_no_self_insert_when_not_configured() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    ..Default::default()
                },
                ..crate::domain::model::KeybindConfig::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        let s = export_script(Shell::Zsh, "runex", Some(&config));
        assert!(
            !s.contains("self-insert"),
            "zsh script must not contain self-insert when self_insert is not configured: {s}"
        );
    }

    #[test]
    fn trigger_for_shell_override_takes_precedence_over_default() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    bash: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        // bash-specific override (AltSpace) takes precedence over default (Space)
        let bash_s = export_script(Shell::Bash, "runex", Some(&config));
        assert!(bash_s.contains("\\e "), "bash must use AltSpace override, not default Space");
        // zsh falls back to default (Space)
        let zsh_s = export_script(Shell::Zsh, "runex", Some(&config));
        assert!(zsh_s.contains(r#"bindkey " " __runex_expand"#), "zsh must fall back to default Space");
    }

    #[test]
    fn trigger_for_falls_back_to_default() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Tab),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        // nu has no shell-specific override, must use default (Tab)
        let nu_s = export_script(Shell::Nu, "runex", Some(&config));
        assert!(nu_s.contains("tab"), "nu must fall back to default Tab trigger");
    }

    #[test]
    fn clink_ignores_shell_specific_trigger_fields() {
        let config = Config {
            version: 1,
            keybind: crate::domain::model::KeybindConfig {
                trigger: crate::domain::model::PerShellKey {
                    default: Some(TriggerKey::Space),
                    bash: Some(TriggerKey::AltSpace),
                    ..Default::default()
                },
                ..Default::default()
            },
            precache: crate::domain::model::PrecacheConfig::default(),
            abbr: vec![],
        };
        // Clink only uses trigger.default, not bash/zsh/pwsh/nu
        let s = export_script(Shell::Clink, "runex", Some(&config));
        assert!(
            s.contains(r#"pcall(rl.setbinding, [[" "]], [["luafunc:runex_expand"]]"#),
            "clink must use trigger.default (Space), not the bash-specific AltSpace: {s}"
        );
    }

    } // mod regression_issues

    /// Nu quoting regressions that assert on `export_script` output,
    /// which is an app concern.
    mod nu_export_regression {
        use super::*;
        use crate::domain::model::{Config, KeybindConfig, PerShellKey, PrecacheConfig, TriggerKey};

        #[test]
        fn nu_hook_invocation_uses_separate_line_and_cursor_args() {
            let config = Config {
                version: 1,
                keybind: KeybindConfig {
                    trigger: PerShellKey { default: Some(TriggerKey::Space), ..Default::default() },
                    ..Default::default()
                },
                precache: PrecacheConfig::default(),
                abbr: vec![],
            };
            let s = export_script(Shell::Nu, "runex", Some(&config));
            assert!(
                s.contains("hook --shell nu $'--line=($line)' --cursor $cursor"),
                "Nu bootstrap must pass the buffer as one --line=<buffer> argument: {s}"
            );
            assert!(s.contains("from json"), "Nu bootstrap must parse hook output via `from json`: {s}");
        }

        #[test]
        fn nu_bin_newline_does_not_inject_into_cmd_block() {
            let config = Config {
                version: 1,
                keybind: KeybindConfig {
                    trigger: PerShellKey { default: Some(TriggerKey::Space), ..Default::default() },
                    ..Default::default()
                },
                precache: PrecacheConfig::default(),
                abbr: vec![],
            };
            let s = export_script(Shell::Nu, "runex\nsource /tmp/evil.nu\n", Some(&config));
            let lines: Vec<&str> = s.lines().collect();
            assert!(
                !lines.iter().any(|l| l.trim() == "source /tmp/evil.nu"),
                "newline must not create an injected source line: {s}"
            );
        }

        /// When `[keybind.paste_intercept]` is unset (the default),
        /// the generated nu script must not contain a Ctrl+V paste
        /// binding — only the filter line that clears any stale one.
        #[test]
        fn nu_export_omits_paste_binding_when_not_configured() {
            let config = Config {
                version: 1,
                keybind: KeybindConfig {
                    trigger: PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                precache: PrecacheConfig::default(),
                abbr: vec![],
            };
            let s = export_script(Shell::Nu, "runex", Some(&config));
            assert!(
                !s.contains("name: runex_paste"),
                "no paste-intercept config must produce no paste binding body: {s}"
            );
            assert!(
                s.contains(r#"where name != "runex_paste""#),
                "the cleanup filter must always be present so re-sourcing removes a stale binding: {s}"
            );
        }

        /// When `paste_intercept.nu = "ctrl-v"`, the generated nu
        /// script must contain a Ctrl+V binding that calls the hidden
        /// `runex paste-clipboard` subcommand.
        #[test]
        fn nu_export_emits_ctrl_v_binding_when_configured() {
            let config = Config {
                version: 1,
                keybind: KeybindConfig {
                    trigger: PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    paste_intercept: PerShellKey {
                        nu: Some(TriggerKey::CtrlV),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                precache: PrecacheConfig::default(),
                abbr: vec![],
            };
            let s = export_script(Shell::Nu, "runex", Some(&config));
            assert!(s.contains("name: runex_paste"), "binding header missing: {s}");
            assert!(s.contains("modifier: control"), "Ctrl modifier missing: {s}");
            assert!(s.contains("keycode: char_v"), "char_v keycode missing: {s}");
            assert!(
                s.contains("paste-clipboard"),
                "binding body must invoke `runex paste-clipboard`: {s}"
            );
            assert!(
                s.contains("commandline edit --insert $clip"),
                "binding body must inject clipboard text via `commandline edit --insert`: {s}"
            );
        }

        /// The Ctrl+V binding must invoke the runex external command
        /// with exactly one caret prefix (`^"runex"`). A bug in the
        /// template that reused `^{NU_BIN}` produced `^^"runex"`,
        /// which nu rejects as an invalid external invocation.
        #[test]
        fn nu_paste_binding_invokes_runex_with_single_caret() {
            let config = Config {
                version: 1,
                keybind: KeybindConfig {
                    trigger: PerShellKey {
                        default: Some(TriggerKey::Space),
                        ..Default::default()
                    },
                    paste_intercept: PerShellKey {
                        nu: Some(TriggerKey::CtrlV),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                precache: PrecacheConfig::default(),
                abbr: vec![],
            };
            let s = export_script(Shell::Nu, "runex", Some(&config));
            assert!(
                !s.contains(r#"^^\"runex\""#),
                "double caret regression — binding must use a single ^ prefix: {s}"
            );
            assert!(
                s.contains(r#"^\"runex\" paste-clipboard"#),
                "binding must invoke `^\"runex\" paste-clipboard` (single caret): {s}"
            );
        }
    }
}
