//! `runex expand --token …` — emit the expansion (or pass-through).
//! `--dry-run` prints diagnostic info instead of the final cast.

use crate::app::expand;
use crate::domain::model::{Config, ExpandResult};
use crate::domain::shell::Shell;

use crate::cmd::format::{format_dry_run_result, which_result_to_json};
use crate::{CmdOutcome, CmdResult, MAX_TOKEN_BYTES};

pub(crate) fn handle(
    token: String,
    config: &Config,
    shell: Shell,
    command_exists: &dyn Fn(&str) -> bool,
    json: bool,
    dry_run: bool,
) -> CmdResult {
    if token.len() > MAX_TOKEN_BYTES {
        eprintln!(
            "error: --token is too long ({} bytes); maximum is {MAX_TOKEN_BYTES}",
            token.len()
        );
        return Ok(CmdOutcome::ExitCode(1));
    }
    if dry_run {
        let result = expand::which_abbr(config, &token, shell, command_exists);
        if json {
            println!("{}", serde_json::to_string_pretty(&which_result_to_json(&result))?);
        } else {
            print!("{}", format_dry_run_result(&token, &result));
        }
    } else {
        let result = expand::expand(config, &token, shell, command_exists);
        if json {
            let v = match &result {
                ExpandResult::Expanded { text: s, .. } => serde_json::json!({
                    "result": "expanded",
                    "token": token,
                    "expansion": s,
                }),
                ExpandResult::PassThrough(s) => serde_json::json!({
                    "result": "pass_through",
                    "token": s,
                }),
            };
            println!("{}", serde_json::to_string_pretty(&v)?);
        } else {
            match result {
                ExpandResult::Expanded { text, cursor_offset } => {
                    if let Some(offset) = cursor_offset {
                        // Output text + unit separator + cursor offset for shell templates
                        print!("{text}\x1f{offset}");
                    } else {
                        print!("{text}");
                    }
                }
                ExpandResult::PassThrough(s) => print!("{s}"),
            }
        }
    }
    Ok(CmdOutcome::Ok)
}

/// A validation failure in a handler returns
/// `Ok(CmdOutcome::ExitCode(1))` instead of calling
/// `std::process::exit(1)`, so it is testable from inside the
/// process without bringing the test process down with it.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmd;

    fn over_long_token() -> String {
        // MAX_TOKEN_BYTES is 1_024; 1025 trips the guard with
        // exactly one byte of slack.
        "a".repeat(MAX_TOKEN_BYTES + 1)
    }

    fn never_exists(_: &str) -> bool {
        false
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
}
