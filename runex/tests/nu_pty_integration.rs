//! End-to-end keystroke test for the nu integration.
//!
//! Spawns a real interactive nu inside a PTY, sources the runex
//! integration script (generated out-of-band into a tempfile because
//! nu's `source` resolves paths at parse time), then sends individual
//! keystrokes including the Space trigger and asserts that the
//! resulting line carries the expansion. This is the closest layer to
//! a user typing in nu — it exercises the reedline keymap binding
//! that runs `executehostcommand` and rewrites `commandline`.
//!
//! Mechanics (PTY launch, sentinel prompt, integration sourcing) live
//! in [`support::pty`]; this file owns only the nu-specific
//! scenarios.

#![cfg(target_family = "unix")]

mod support;

use support::pty::{PtySession, PtyShell};
use support::subprocess::{runex_bin_str, shell_available, write_simple_config};

#[test]
fn space_triggers_expand_for_known_token() {
    if !shell_available("nu") {
        eprintln!("skipping: nu not available");
        return;
    }
    let config = write_simple_config("gcm", "echo EXPANDED");
    let mut session = PtySession::spawn(PtyShell::Nu, runex_bin_str(), config.path())
        .expect("the shell is installed, so a PTY session that fails to bootstrap is a real failure, not a skip");

    // Type `gcm` then Space. The keymap binding should fire
    // executehostcommand which calls runex hook, rewrites commandline
    // to `echo EXPANDED `, and the next Enter submits the line. We
    // assert on the visible echo (`EXPANDED`) which proves the
    // expansion ran end to end inside reedline.
    session.send("gcm ");
    session.send_line("");

    session
        .expect_regex(r"EXPANDED")
        .expect("nu should have echoed EXPANDED after the gcm<Space> expansion");
}

/// Issue #50: a line that starts with `-` reaches `runex hook` as the
/// value of `--line`, not as a flag, so a rule whose key is `-n` expands.
#[test]
fn space_expands_a_line_that_starts_with_a_dash() {
    if !shell_available("nu") {
        eprintln!("skipping: nu not available");
        return;
    }
    let config = write_simple_config("-n", "echo EXPANDED");
    let mut session = PtySession::spawn(PtyShell::Nu, runex_bin_str(), config.path())
        .expect("the shell is installed, so a PTY session that fails to bootstrap is a real failure, not a skip");

    session.send("-n ");
    session.send_line("");

    session
        .expect_regex(r"EXPANDED")
        .expect("nu should have expanded -n<Space> to `echo EXPANDED`");
}

/// nu counts its cursor in grapheme clusters. Each flag is one cluster
/// of two characters, so a cursor read as a character count falls
/// inside the token and the rule does not fire.
///
/// The line has no space before the trigger, because nu drops what is
/// typed after the first one while the binding runs. `R42X` is on the
/// screen only if the expansion ran; its source text and nu's history
/// hints do not contain it.
#[test]
fn space_expands_after_characters_that_nu_counts_as_one() {
    if !shell_available("nu") {
        eprintln!("skipping: nu not available");
        return;
    }
    let config = write_simple_config("🇯🇵gcm", "print (['R' '42' 'X'] | str join)");
    let mut session = PtySession::spawn(PtyShell::Nu, runex_bin_str(), config.path())
        .expect("the shell is installed, so a PTY session that fails to bootstrap is a real failure, not a skip");

    session.send("🇯🇵gcm ");
    session.send_line("");

    session
        .expect_regex("R42X")
        .expect("nu should have expanded the token with the flag");
}
