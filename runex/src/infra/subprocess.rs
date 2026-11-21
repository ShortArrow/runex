//! Run a child process with a wall-clock timeout and a cap on the
//! stdout it may produce.

use std::time::Duration;

/// Maximum bytes read from a subprocess's stdout.
/// Prevents a misbehaving or malicious shell from causing unbounded heap
/// allocation during alias enumeration (e.g., outputting /dev/zero data within
/// the timeout window).  Output exceeding this limit is treated as invalid and
/// an empty alias map is returned.
pub(crate) const MAX_SUBPROCESS_OUTPUT_BYTES: usize = 4 * 1024 * 1024; // 4 MB

/// Set O_NONBLOCK on fd so reads return EAGAIN instead of blocking.
#[cfg(unix)]
fn set_nonblocking(fd: std::os::unix::io::RawFd) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            let _ = libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

/// Returns true if fd has data available within the given millisecond budget.
#[cfg(unix)]
fn poll_readable(fd: std::os::unix::io::RawFd, millis: i32) -> bool {
    let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut pfd, 1, millis) > 0 }
}

/// Send SIGKILL to the process group rooted at pid without waiting for exit.
#[cfg(unix)]
fn kill_process_group(pid: u32) {
    unsafe { libc::kill(-(pid as i32), libc::SIGKILL); }
}

#[cfg(unix)]
enum DrainResult { Drained, Overflow }

/// Read all currently available bytes from fd into buf up to limit total bytes.
///
/// Returns Overflow when buf would exceed limit, indicating the caller must abort.
#[cfg(unix)]
fn drain_readable(fd: std::os::unix::io::RawFd, buf: &mut Vec<u8>, limit: usize) -> DrainResult {
    let mut chunk = [0u8; 4096];
    loop {
        let n = unsafe {
            libc::read(fd, chunk.as_mut_ptr() as *mut libc::c_void, chunk.len())
        };
        if n <= 0 {
            return DrainResult::Drained;
        }
        buf.extend_from_slice(&chunk[..n as usize]);
        if buf.len() > limit {
            return DrainResult::Overflow;
        }
    }
}

/// Why [`run_capped`] returned no output.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RunError {
    /// The child could not be started; `NotFound` means no such program.
    #[error("could not start: {0}")]
    Spawn(std::io::Error),
    /// The child was still running at the deadline and was killed.
    #[error("timed out")]
    Timeout,
    /// stdout went past the byte cap.
    #[error("output exceeded the size cap")]
    Overflow,
    /// The child exited unsuccessfully.
    #[error("exited with {0}")]
    Failed(std::process::ExitStatus),
}

/// Run a command with a timeout.
///
/// Returns `Some(stdout bytes)` when the child exits successfully within
/// `timeout_secs` seconds and its output fits within [`MAX_SUBPROCESS_OUTPUT_BYTES`].
/// Returns `None` if the child times out, exits with a non-zero status, or produces
/// oversized output.
pub(crate) fn run_with_timeout(
    program: &str,
    args: &[&str],
    env_path: Option<&str>,
    timeout_secs: u64,
) -> Option<Vec<u8>> {
    run_capped(
        program,
        args,
        env_path,
        Duration::from_secs(timeout_secs),
        MAX_SUBPROCESS_OUTPUT_BYTES,
    )
    .ok()
}

/// Run `program` with stdin and stderr closed, reading its stdout while
/// it runs. Returns the stdout of a child that exits successfully
/// within `timeout` having written at most `max_bytes`.
///
/// On Unix the child leads its own process group, and the whole group
/// is killed at the deadline or on overflow.
#[cfg(unix)]
pub(crate) fn run_capped(
    program: &str,
    args: &[&str],
    env_path: Option<&str>,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>, RunError> {
    use std::os::unix::io::AsRawFd;
    use std::os::unix::process::CommandExt;

    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());
    if let Some(path) = env_path {
        cmd.env("PATH", path);
    }
    cmd.process_group(0);

    let mut child = cmd.spawn().map_err(RunError::Spawn)?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let fd = stdout.as_raw_fd();
    set_nonblocking(fd);
    let deadline = std::time::Instant::now() + timeout;
    let mut buf = Vec::new();

    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            kill_process_group(child.id());
            return Err(RunError::Timeout);
        }
        let millis = remaining.as_millis().min(i32::MAX as u128) as i32;
        if poll_readable(fd, millis)
            && let DrainResult::Overflow = drain_readable(fd, &mut buf, max_bytes)
        {
            kill_process_group(child.id());
            return Err(RunError::Overflow);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                drain_readable(fd, &mut buf, max_bytes);
                if buf.len() > max_bytes {
                    return Err(RunError::Overflow);
                }
                if !status.success() {
                    return Err(RunError::Failed(status));
                }
                return Ok(buf);
            }
            Ok(None) => continue,
            Err(e) => return Err(RunError::Spawn(e)),
        }
    }
}

/// Run `program` with stdin and stderr closed, reading its stdout while
/// it runs. Returns the stdout of a child that exits successfully
/// within `timeout` having written at most `max_bytes`.
///
/// stdout is read on a separate thread so the deadline holds even while
/// the child keeps the pipe open. On timeout only the direct child is
/// killed; a grandchild that inherited the pipe keeps the reader thread
/// blocked, and that thread is left behind rather than joined.
#[cfg(not(unix))]
pub(crate) fn run_capped(
    program: &str,
    args: &[&str],
    env_path: Option<&str>,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>, RunError> {
    use std::sync::mpsc;
    use std::time::Instant;

    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());
    if let Some(path) = env_path {
        cmd.env("PATH", path);
    }

    let mut child = cmd.spawn().map_err(RunError::Spawn)?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read_capped(stdout, max_bytes));
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::Timeout);
            }
        }
    };

    let buf = rx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| RunError::Timeout)?;
    if buf.len() > max_bytes {
        return Err(RunError::Overflow);
    }
    if !status.success() {
        return Err(RunError::Failed(status));
    }
    Ok(buf)
}

/// Read `reader` to its end, or until one byte past `limit` so the
/// caller can tell an oversized stream from one that fits exactly.
#[cfg(not(unix))]
fn read_capped(reader: impl std::io::Read, limit: usize) -> Vec<u8> {
    use std::io::Read;
    let mut buf = Vec::new();
    let _ = reader.take(limit as u64 + 1).read_to_end(&mut buf);
    buf
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::infra::shell_alias::ALIAS_SUBPROCESS_TIMEOUT_SECS;

    /// A shell that emits gigabytes of output must not cause OOM.
    ///
    /// Strategy: create a script that writes `MAX_SUBPROCESS_OUTPUT_BYTES * 2` bytes in a
    /// single `dd` call then exits 0.  Using `exit 0` (not timeout) ensures we test the
    /// size cap rather than the timeout path.  `dd` with a large block size is fast enough
    /// that the process exits well within the timeout window.
    #[test]
    #[cfg(unix)]
    fn run_with_timeout_caps_output_size() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let fake_sh = dir.path().join("flood");
        let bs = MAX_SUBPROCESS_OUTPUT_BYTES * 2;
        let script = format!("#!/bin/sh\ndd if=/dev/zero bs={bs} count=1 2>/dev/null; exit 0\n");
        fs::write(&fake_sh, &script).unwrap();
        fs::set_permissions(&fake_sh, fs::Permissions::from_mode(0o755)).unwrap();

        let result = run_with_timeout(
            fake_sh.to_str().unwrap(),
            &[],
            None,
            ALIAS_SUBPROCESS_TIMEOUT_SECS,
        );

        assert!(
            result.is_none(),
            "run_with_timeout must return None when output exceeds MAX_SUBPROCESS_OUTPUT_BYTES"
        );
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    /// A child that outlives the deadline must not hold the caller:
    /// `runex doctor` spawns pwsh through this runner, and a pwsh that
    /// hangs must cost the timeout, not the whole run. `ping -n 30`
    /// is a real executable that runs for about 29 seconds.
    #[test]
    fn run_with_timeout_returns_none_when_the_child_outlives_the_deadline() {
        let start = std::time::Instant::now();
        let result = run_with_timeout("ping", &["-n", "30", "127.0.0.1"], None, 1);
        let elapsed = start.elapsed();

        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "run_with_timeout must return near its 1 s deadline; took {elapsed:?}"
        );
        assert!(result.is_none(), "a timed-out child must yield None");
    }

    /// A child that finishes in time still has its stdout returned.
    #[test]
    fn run_with_timeout_returns_stdout_of_a_child_that_exits_in_time() {
        let result = run_with_timeout("cmd", &["/C", "echo runex"], None, 5);
        let stdout = String::from_utf8(result.expect("cmd must exit in time")).unwrap();
        assert_eq!(stdout.trim(), "runex");
    }

    /// Output past [`MAX_SUBPROCESS_OUTPUT_BYTES`] yields `None` on the
    /// threaded Windows reader as it does on Unix.
    #[test]
    fn run_with_timeout_returns_none_when_output_exceeds_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big.txt");
        std::fs::write(&big, vec![b'a'; MAX_SUBPROCESS_OUTPUT_BYTES + 1]).unwrap();

        let result = run_with_timeout("cmd", &["/C", "type", big.to_str().unwrap()], None, 10);

        assert!(result.is_none(), "oversized output must yield None");
    }
}
