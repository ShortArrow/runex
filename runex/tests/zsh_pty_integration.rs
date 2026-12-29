//! End-to-end keystroke test for the zsh integration.
//!
//! Mirrors `bash_pty_integration.rs`: spawns an interactive zsh in
//! a PTY through the shared [`support::pty`] harness, sources the
//! runex integration script, then sends a token + Space and asserts
//! the expanded command actually runs.
//!
//! zsh-only differences from the bash counterpart:
//! * `zsh -f` (no rcfiles) instead of `--norc --noprofile`.
//! * The harness installs `PROMPT='__RUNEX_PROMPT__> '` instead of
//!   bash's `PS1`. zsh would otherwise emit a multi-line default
//!   prompt that the regex would have to dance around.
//!
//! Skip-on-missing: every test bails silently when `zsh` isn't on
//! `$PATH` so Linux runners without it (and Windows generally)
//! don't fail.

#![cfg(target_family = "unix")]

mod support;

use support::pty::{PtySession, PtyShell};
use support::subprocess::{runex_bin_str, shell_available, write_simple_config};

#[test]
fn space_triggers_expand_for_known_token() {
    if !shell_available("zsh") {
        eprintln!("skipping: zsh not available");
        return;
    }
    let config = write_simple_config("gcm", "echo EXPANDED");
    let mut session = PtySession::spawn(PtyShell::Zsh, runex_bin_str(), config.path())
        .expect("the shell is installed, so a PTY session that fails to bootstrap is a real failure, not a skip");

    // Same shape as the bash test: type the abbr, then Space (the
    // configured trigger). The zle widget bound by the integration
    // script should rewrite the buffer to `echo EXPANDED ` and then
    // Enter submits the line.
    session.send("gcm ");
    session.send_line("");

    session
        .expect_regex(r"EXPANDED")
        .expect("zsh should have echoed EXPANDED after the gcm<Space> expansion");
}

/// Issue #50: a line that starts with `-` reaches `runex hook` as the
/// value of `--line`, not as a flag, so a rule whose key is `-n` expands.
#[test]
fn space_expands_a_line_that_starts_with_a_dash() {
    if !shell_available("zsh") {
        eprintln!("skipping: zsh not available");
        return;
    }
    let config = write_simple_config("-n", "echo EXPANDED");
    let mut session = PtySession::spawn(PtyShell::Zsh, runex_bin_str(), config.path())
        .expect("the shell is installed, so a PTY session that fails to bootstrap is a real failure, not a skip");

    session.send("-n ");
    session.send_line("");

    session
        .expect_regex(r"EXPANDED")
        .expect("zsh should have expanded -n<Space> to `echo EXPANDED`");
}

/// A key that is also a shell alias: Enter alone runs the alias, and
/// the Space widget rewrites the buffer before zsh looks at aliases,
/// so `ls<Space>` expands. The alias prints `ALIASED<n>` with a
/// counter, in two quoted halves so the word appears only when the
/// alias runs; a second run would print `ALIASED2`.
#[test]
fn enter_runs_the_alias_and_space_expands_a_key_that_is_also_an_alias() {
    if !shell_available("zsh") {
        eprintln!("skipping: zsh not available");
        return;
    }
    let config = write_simple_config("lx", "echo EXPANDED");
    let mut session = PtySession::spawn(PtyShell::Zsh, runex_bin_str(), config.path())
        .expect("the shell is installed, so a PTY session that fails to bootstrap is a real failure, not a skip");

    session.send_line("n=0; alias ls='echo ALI''ASED$((++n))'");
    session.send_line("ls");
    session
        .expect_regex(r"ALIASED1")
        .expect("Enter straight after `ls` runs the alias");

    session.send("ls ");
    session.send_line("; echo 'RX''DONE'");
    session
        .expect_regex("RXDONE")
        .expect("the second line ran");
    assert!(session.saw("EXPANDED"), "`ls<Space>` should expand although `ls` is an alias");
    assert!(
        !session.saw("ALIASED2"),
        "the buffer was rewritten before zsh could apply the alias"
    );
}
