//! System clipboard text reader.
//!
//! Used by `cmd::paste_clipboard` to feed the nu Ctrl+V binding so a
//! paste bypasses the abbreviation trigger entirely (the binding does
//! not see individual space keystrokes during paste, so the
//! mid-paste-trigger problem documented for nu does not happen).
//!
//! ## Provider chain
//!
//! - Windows: native API via the `windows-sys` crate — OpenClipboard +
//!   GetClipboardData(CF_UNICODETEXT) + GlobalLock, all wrapped in an
//!   RAII guard so panics still close the clipboard.
//! - WSL: tries Linux providers first (a Wayland or X server may be
//!   running under WSLg) and falls back to `powershell.exe Get-Clipboard`
//!   so users without a GUI session can still paste from Windows.
//! - Linux: `wl-paste` → `xclip -selection clipboard -o` →
//!   `xsel --clipboard --output`. First successful one wins.
//! - macOS: `pbpaste` (always available on stock macOS).
//!
//! Each external command runs through `infra::subprocess::run_capped`
//! with a 500 ms deadline, so a hung `xclip` against a missing X server
//! doesn't block the runex hook indefinitely, and its stdout is read
//! while it runs and cut off at [`MAX_PROVIDER_OUTPUT_BYTES`].
//!
//! Empty clipboard returns `Ok(String::new())` rather than an error
//! variant — the cmd-side handler emits empty stdout, the nu binding
//! sees `is-empty`, no-op insert, no surprise.

use std::io;

#[cfg(unix)]
use std::sync::OnceLock;

/// Maximum bytes we are willing to inject from the clipboard into the
/// shell command line. Distinct from `MAX_HOOK_LINE_BYTES` (16 KiB)
/// because paste is a user-initiated single event whereas the hook
/// fires per keystroke; sharing the cap would conflate threat models.
/// 1 MiB is generous enough for multi-line code paste while still
/// putting an upper bound on the worst-case `commandline edit
/// --insert` string the shell has to absorb.
pub(crate) const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024;

/// Maximum bytes read from a provider's stdout. `powershell.exe` on WSL
/// returns UTF-16LE with a two-byte BOM, so text that fits
/// [`MAX_CLIPBOARD_BYTES`] once decoded can take twice that plus two on
/// the pipe.
#[cfg(unix)]
const MAX_PROVIDER_OUTPUT_BYTES: usize = 2 * MAX_CLIPBOARD_BYTES + 2;

#[cfg(unix)]
const PROVIDER_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Debug, thiserror::Error)]
pub(crate) enum ClipboardError {
    #[error(
        "clipboard provider not available (install xclip / wl-paste / xsel, \
         or use WSL with powershell.exe in PATH)"
    )]
    NoProvider,
    // Only the unix external-provider path (xclip / wl-paste /
    // powershell.exe bridge) enforces the 500 ms deadline; the
    // Windows native reader is synchronous.
    #[cfg(unix)]
    #[error("clipboard read timed out after 500 ms")]
    Timeout,
    #[error("clipboard text exceeds maximum size of {cap} bytes")]
    TooLarge { cap: usize },
    #[error("clipboard text is not valid UTF-8 / UTF-16")]
    Decode,
    #[error("OS error: {0}")]
    Io(#[from] io::Error),
}

/// Read the system clipboard text.
///
/// Returns `Ok(String::new())` when the clipboard is empty or holds
/// only non-text data (image, file list, …). Returns
/// [`ClipboardError::NoProvider`] when no usable provider can be
/// reached so the cmd-side handler can surface a helpful "install
/// xclip" hint.
pub(crate) fn read_clipboard_text() -> Result<String, ClipboardError> {
    let raw = read_raw()?;
    if raw.len() > MAX_CLIPBOARD_BYTES {
        return Err(ClipboardError::TooLarge { cap: MAX_CLIPBOARD_BYTES });
    }
    Ok(raw)
}

// ─── Windows native ─────────────────────────────────────────────────

#[cfg(windows)]
fn read_raw() -> Result<String, ClipboardError> {
    
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    /// `CF_UNICODETEXT = 13` per `winuser.h`. windows-sys exposes it
    /// via the constant; we redeclare here to avoid pulling in
    /// `Win32_UI_*` features for a single integer.
    const CF_UNICODETEXT: u32 = 13;

    /// RAII guard so `CloseClipboard` runs even on panic (e.g. the
    /// `String::from_utf16` path below). Pairing OpenClipboard with
    /// CloseClipboard is required by Windows; failing to close locks
    /// the clipboard for every other process on the system.
    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            // Safety: OpenClipboard succeeded (we only construct
            // this guard after a successful open). CloseClipboard
            // ignores subsequent calls and never panics.
            unsafe { CloseClipboard() };
        }
    }

    // Safety: passing `0` as HWND is the documented "use the current
    // task's foreground window" path. Returns 0 on failure (clipboard
    // is owned by another process — typical when the user is
    // mid-drag).
    let opened = unsafe { OpenClipboard(0 as _) };
    if opened == 0 {
        return Err(ClipboardError::NoProvider);
    }
    let _guard = ClipboardGuard;

    // Safety: GetClipboardData returns NULL when the requested format
    // is not available. CF_UNICODETEXT covers every text-bearing app
    // because Windows synthesizes it from CF_TEXT/CF_OEMTEXT
    // automatically.
    let handle: HANDLE = unsafe { GetClipboardData(CF_UNICODETEXT) };
    if handle.is_null() {
        // No text on clipboard (image / file list / etc.). Return
        // empty rather than an error — matches the contract that the
        // nu binding silently no-ops on empty.
        return Ok(String::new());
    }

    // Safety: GlobalLock returns NULL on failure. The returned ptr is
    // owned by the clipboard; we must call GlobalUnlock when done but
    // must NOT free it.
    let locked = unsafe { GlobalLock(handle as _) } as *const u16;
    if locked.is_null() {
        return Err(ClipboardError::Io(io::Error::other(
            "GlobalLock failed",
        )));
    }

    // Safety: `handle` is the clipboard's global memory object, locked
    // above. GlobalSize returns its allocated size in bytes, or 0 on
    // failure, which reads as an empty buffer.
    let units = unsafe { GlobalSize(handle as _) } / 2;

    // Safety: GlobalLock returned a pointer to an allocation of at
    // least `units` u16 values, so the slice stays inside it even when
    // a malformed payload omits its NUL terminator. We hold the
    // clipboard guard so the OS won't reuse the buffer.
    let slice = unsafe { std::slice::from_raw_parts(locked, units) };
    let result = text_from_clipboard_units(slice);

    // Safety: GlobalUnlock balances the GlobalLock above. Ignoring
    // the return value is documented behaviour for read-only locks.
    unsafe { GlobalUnlock(handle as _) };

    result
}

/// Decode the CF_UNICODETEXT units of a clipboard buffer: the text up
/// to the first NUL, or the whole buffer when it has no terminator.
///
/// Every UTF-16 unit takes at least one UTF-8 byte, so a text of more
/// than [`MAX_CLIPBOARD_BYTES`] units cannot fit the UTF-8 cap and is
/// reported as too large without being decoded.
#[cfg(windows)]
fn text_from_clipboard_units(units: &[u16]) -> Result<String, ClipboardError> {
    let len = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    if len > MAX_CLIPBOARD_BYTES {
        return Err(ClipboardError::TooLarge { cap: MAX_CLIPBOARD_BYTES });
    }
    String::from_utf16(&units[..len]).map_err(|_| ClipboardError::Decode)
}

// ─── Unix (Linux / macOS / WSL) ─────────────────────────────────────

#[cfg(unix)]
fn read_raw() -> Result<String, ClipboardError> {
    let mut last_err: Option<ClipboardError> = None;
    for provider in providers() {
        match try_provider(provider) {
            Ok(text) => return Ok(strip_bom(text)),
            Err(ClipboardError::NoProvider) => continue, // command not found
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or(ClipboardError::NoProvider))
}

/// `(command, args)` for each clipboard provider, in priority order.
#[cfg(unix)]
fn providers() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut chain: Vec<(&'static str, Vec<&'static str>)> = Vec::new();

    if cfg!(target_os = "macos") {
        chain.push(("pbpaste", vec![]));
        return chain;
    }

    // Linux (incl. WSL): try GUI providers first. xclip / xsel cope
    // when an X server is reachable; wl-paste covers Wayland.
    chain.push(("wl-paste", vec!["--no-newline"]));
    chain.push(("xclip", vec!["-selection", "clipboard", "-o"]));
    chain.push(("xsel", vec!["--clipboard", "--output"]));

    if is_wsl() {
        // WSLg may not be available on every WSL distro; fall back
        // to bridging into Windows via PowerShell. `Get-Clipboard`
        // returns the same CF_UNICODETEXT payload the native reader
        // would surface, but encoded UTF-16LE with a BOM (we strip).
        chain.push(("powershell.exe", vec!["-NoProfile", "-Command", "Get-Clipboard"]));
    }

    chain
}

#[cfg(unix)]
fn is_wsl() -> bool {
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .map(|s| s.to_lowercase().contains("microsoft"))
            .unwrap_or(false)
    })
}

#[cfg(unix)]
fn try_provider(provider: (&str, Vec<&str>)) -> Result<String, ClipboardError> {
    use crate::infra::subprocess::{run_capped, RunError};

    let (cmd, args) = provider;
    match run_capped(cmd, &args, None, PROVIDER_TIMEOUT, MAX_PROVIDER_OUTPUT_BYTES) {
        Ok(stdout) => decode(&stdout),
        Err(RunError::Spawn(e)) if e.kind() == io::ErrorKind::NotFound => {
            Err(ClipboardError::NoProvider)
        }
        Err(RunError::Spawn(e)) => Err(ClipboardError::Io(e)),
        Err(RunError::Timeout) => Err(ClipboardError::Timeout),
        Err(RunError::Overflow) => Err(ClipboardError::TooLarge { cap: MAX_CLIPBOARD_BYTES }),
        // wl-paste exits 1 when nothing is on the Wayland clipboard;
        // treat that like an empty clipboard rather than escalating.
        Err(RunError::Failed(_)) if cmd == "wl-paste" => Ok(String::new()),
        Err(RunError::Failed(status)) => Err(ClipboardError::Io(io::Error::other(format!(
            "{cmd} exited with status {status}"
        )))),
    }
}

#[cfg(unix)]
fn decode(bytes: &[u8]) -> Result<String, ClipboardError> {
    // PowerShell on WSL emits UTF-16LE with a leading BOM. Detect
    // that path and re-decode; everything else (xclip / wl-paste /
    // pbpaste) is already UTF-8.
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let payload = &bytes[2..];
        if !payload.len().is_multiple_of(2) {
            return Err(ClipboardError::Decode);
        }
        let (pairs, _) = payload.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        return String::from_utf16(&units).map_err(|_| ClipboardError::Decode);
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| ClipboardError::Decode)
}

#[cfg(unix)]
fn strip_bom(mut s: String) -> String {
    // UTF-8 BOM (EF BB BF) sometimes survives PowerShell pipeline →
    // decode; Get-Clipboard via -Raw also adds a trailing CRLF that
    // we leave alone (multi-line paste should preserve user intent).
    if s.starts_with('\u{FEFF}') {
        s.replace_range(..'\u{FEFF}'.len_utf8(), "");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_bytes_is_one_mib() {
        assert_eq!(MAX_CLIPBOARD_BYTES, 1024 * 1024);
    }

    #[test]
    fn too_large_error_includes_cap() {
        let e = ClipboardError::TooLarge { cap: MAX_CLIPBOARD_BYTES };
        let msg = format!("{e}");
        assert!(msg.contains("1048576"));
    }

    #[cfg(unix)]
    #[test]
    fn strip_bom_removes_leading_utf8_bom() {
        assert_eq!(strip_bom("\u{FEFF}hello".to_string()), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn strip_bom_preserves_text_without_bom() {
        assert_eq!(strip_bom("hello".to_string()), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn decode_handles_utf8() {
        assert_eq!(decode(b"hello").unwrap(), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn decode_handles_utf16le_bom() {
        // "hi" as UTF-16LE: 0x68 0x00 0x69 0x00
        let bytes = vec![0xFF, 0xFE, 0x68, 0x00, 0x69, 0x00];
        assert_eq!(decode(&bytes).unwrap(), "hi");
    }

    #[cfg(unix)]
    #[test]
    fn decode_rejects_truncated_utf16le_bom() {
        // BOM + 3 bytes (odd length).
        let bytes = vec![0xFF, 0xFE, 0x68, 0x00, 0x69];
        assert!(matches!(decode(&bytes), Err(ClipboardError::Decode)));
    }

    /// A provider's stdout is read while it runs, so text larger than
    /// the pipe buffer arrives whole instead of stalling the provider
    /// until the deadline.
    #[cfg(unix)]
    #[test]
    fn try_provider_returns_text_larger_than_a_pipe_buffer() {
        let text = try_provider(("sh", vec!["-c", "yes a | head -c 200000"]))
            .expect("a 200 000 byte clipboard must be read within the deadline");
        assert_eq!(text.len(), 200_000);
    }

    /// Reading stops at the byte cap, and the provider's output past it
    /// is reported as too large rather than buffered.
    #[cfg(unix)]
    #[test]
    fn try_provider_reports_too_large_past_the_read_cap() {
        let n = 2 * MAX_CLIPBOARD_BYTES + 3;
        let script = format!("yes a | head -c {n}");
        let result = try_provider(("sh", vec!["-c", script.as_str()]));
        assert!(
            matches!(result, Err(ClipboardError::TooLarge { .. })),
            "expected TooLarge, got {result:?}"
        );
    }

    #[cfg(windows)]
    mod clipboard_units {
        use super::*;

        fn units(s: &str) -> Vec<u16> {
            s.encode_utf16().collect()
        }

        #[test]
        fn stops_at_the_first_nul() {
            let mut buf = units("hi");
            buf.extend([0, u16::from(b'x')]);
            assert_eq!(text_from_clipboard_units(&buf).unwrap(), "hi");
        }

        /// A buffer without a terminator ends at its own size.
        #[test]
        fn reads_a_buffer_without_a_terminator_to_its_end() {
            assert_eq!(text_from_clipboard_units(&units("hi")).unwrap(), "hi");
        }

        /// Every UTF-16 unit takes at least one UTF-8 byte, so a text of
        /// MAX_CLIPBOARD_BYTES units can still fit the UTF-8 cap and is
        /// returned whole.
        #[test]
        fn returns_a_text_of_max_clipboard_bytes_units_whole() {
            let buf = vec![u16::from(b'a'); MAX_CLIPBOARD_BYTES];
            let text = text_from_clipboard_units(&buf).unwrap();
            assert_eq!(text.len(), MAX_CLIPBOARD_BYTES);
        }

        /// A text past the cap is an error, not a truncated paste.
        #[test]
        fn reports_too_large_past_the_cap_instead_of_truncating() {
            let buf = vec![u16::from(b'a'); MAX_CLIPBOARD_BYTES + 1];
            let result = text_from_clipboard_units(&buf);
            assert!(
                matches!(result, Err(ClipboardError::TooLarge { .. })),
                "expected TooLarge, got {:?}",
                result.map(|t| t.len())
            );
        }

        #[test]
        fn rejects_unpaired_surrogates() {
            assert!(matches!(
                text_from_clipboard_units(&[0xD800]),
                Err(ClipboardError::Decode)
            ));
        }
    }
}
