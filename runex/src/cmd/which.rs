//! `runex which <token>` — show the rule that would match the token.

use crate::app::expand;
use crate::domain::model::Config;
use crate::domain::shell::Shell;

use crate::cmd::format::{format_which_result, which_result_to_json};
use crate::{CmdOutcome, CmdResult, MAX_TOKEN_BYTES};

pub(crate) fn handle(
    token: String,
    config: &Config,
    shell: Shell,
    command_exists: &dyn Fn(&str) -> bool,
    json: bool,
    why: bool,
) -> CmdResult {
    if token.len() > MAX_TOKEN_BYTES {
        eprintln!(
            "error: token is too long ({} bytes); maximum is {MAX_TOKEN_BYTES}",
            token.len()
        );
        return Ok(CmdOutcome::ExitCode(1));
    }
    let result = expand::which_abbr(config, &token, shell, command_exists);
    if json {
        println!("{}", serde_json::to_string_pretty(&which_result_to_json(&result))?);
    } else {
        println!("{}", format_which_result(&result, why));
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
}
