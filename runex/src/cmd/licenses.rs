//! `runex licenses` — print the license of runex and of the libraries
//! compiled into the executable, so that the texts travel with every
//! copy of it, however it was installed.

use std::io::{ErrorKind, Write};

use crate::{CmdOutcome, CmdResult};

const LICENSE: &str = include_str!("../../LICENSE");
const THIRD_PARTY: &str = include_str!("../../THIRD_PARTY_LICENSES.md");

pub(crate) fn handle() -> CmdResult {
    match write!(std::io::stdout().lock(), "{LICENSE}\n{THIRD_PARTY}") {
        // The reader has seen enough, as in `runex licenses | head`.
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Ok(CmdOutcome::Ok),
        result => Ok(result.map(|()| CmdOutcome::Ok)?),
    }
}
