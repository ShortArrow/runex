//! End-to-end keystroke test for the clink integration.
//!
//! Starts cmd.exe in a pseudo-console (no window), injects the
//! installed clink with a profile and a script folder of its own, loads
//! the script `runex export clink` prints, and types. A second script
//! binds Ctrl-T to write clink's own view of the line (buffer and
//! cursor) to a file, so the assertions read what clink holds, not what
//! the screen shows.
//!
//! clink also reads the default settings of its install folder and any
//! script folder registered for the user; the test does not change them.
//!
//! Skips when clink is not installed at its default location.

#![cfg(windows)]

mod support;

use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use support::subprocess::runex_bin_str;

const CTRL_T: &str = "\x14";
const LEFT: &str = "\x1b[D";
/// Ctrl-E, then Ctrl-U: to the end of the line, then delete back.
const CLEAR_LINE: &str = "\x05\x15";
const DEADLINE: Duration = Duration::from_secs(20);

const PROBE_LUA: &str = r#"
local function report(text)
    local f = io.open(os.getenv("RUNEX_TEST_REPORT"), "ab")
    f:write(text .. "\n")
    f:close()
end
clink.onbeginedit(function() report("ready") end)
function runex_test_report(rl_buffer)
    report(rl_buffer:getcursor() .. ":" .. rl_buffer:getbuffer())
end
rl.setbinding([["\C-t"]], [["luafunc:runex_test_report"]])
"#;

fn clink_exe() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|dir| Path::new(&dir).join("clink").join("clink_x64.exe"))
        .find(|exe| exe.is_file())
}

const STD_HANDLES: [u32; 3] = [-10i32 as u32, -11i32 as u32, -12i32 as u32];

unsafe extern "system" {
    fn GetStdHandle(id: u32) -> *mut c_void;
    fn SetStdHandle(id: u32, handle: *mut c_void) -> i32;
}

/// Start `command` on a pseudo-console. A child started by a process
/// whose own standard handles are redirected inherits those instead of
/// the pseudo-console, so they are cleared for the start. The handles
/// belong to the whole process: this file must keep to one test, or
/// take a lock here.
fn spawn_on_pseudo_console(command: Command) -> conpty::Process {
    let saved = STD_HANDLES.map(|id| unsafe { GetStdHandle(id) });
    for id in STD_HANDLES {
        unsafe { SetStdHandle(id, std::ptr::null_mut()) };
    }
    let spawned = conpty::Process::spawn(command);
    for (id, handle) in STD_HANDLES.into_iter().zip(saved) {
        unsafe { SetStdHandle(id, handle) };
    }
    spawned.expect("cmd.exe starts on a pseudo-console")
}

struct Clink {
    process: conpty::Process,
    keys: conpty::io::PipeWriter,
    screen: Arc<Mutex<Vec<u8>>>,
    report: PathBuf,
    seen: usize,
    _dir: tempfile::TempDir,
}

impl Clink {
    fn start(clink: &Path) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (scripts, profile) = (root.join("scripts"), root.join("profile"));
        std::fs::create_dir(&scripts).unwrap();
        std::fs::create_dir(&profile).unwrap();
        std::fs::write(profile.join("clink_settings"), "clink.autoupdate = off\n").unwrap();
        let config = root.join("config.toml");
        std::fs::write(
            &config,
            "version = 1\n[keybind.trigger]\ndefault = \"space\"\n\
             [[abbr]]\nkey = \"gst\"\nexpand = \"git status\"\n",
        )
        .unwrap();
        let export = Command::new(runex_bin_str())
            .arg("--config")
            .arg(&config)
            .args(["export", "clink", "--bin", runex_bin_str()])
            .output()
            .unwrap();
        assert!(export.status.success(), "{}", String::from_utf8_lossy(&export.stderr));
        std::fs::write(scripts.join("runex.lua"), &export.stdout).unwrap();
        std::fs::write(scripts.join("report.lua"), PROBE_LUA).unwrap();

        let report = root.join("report.txt");
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/q"])
            .env("RUNEX_CONFIG", &config)
            .env("RUNEX_TEST_REPORT", &report);
        let mut process = spawn_on_pseudo_console(cmd);
        let mut output = process.output().unwrap();
        let screen = Arc::new(Mutex::new(Vec::new()));
        let shown = Arc::clone(&screen);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n @ 1..) = output.read(&mut chunk) {
                shown.lock().unwrap().extend_from_slice(&chunk[..n]);
            }
        });
        let keys = process.input().unwrap();
        let mut session = Clink { process, keys, screen, report, seen: 0, _dir: dir };
        session.press(&format!(
            "\"{}\" inject -q -p \"{}\" -s \"{}\"\r",
            clink.display(),
            profile.display(),
            scripts.display()
        ));
        assert_eq!(session.next_report(), b"ready", "clink starts and loads the scripts");
        session
    }

    fn press(&mut self, keys: &str) {
        self.keys.write_all(keys.as_bytes()).unwrap();
        self.keys.flush().unwrap();
    }

    /// The next line of the report, as bytes: a damaged buffer is not
    /// UTF-8.
    fn next_report(&mut self) -> Vec<u8> {
        let start = Instant::now();
        loop {
            let bytes = std::fs::read(&self.report).unwrap_or_default();
            let mut lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
            lines.pop();
            if let Some(line) = lines.get(self.seen) {
                self.seen += 1;
                return line.to_vec();
            }
            if start.elapsed() > DEADLINE {
                let screen = self.screen.lock().unwrap().clone();
                panic!("no report from clink; screen: {:?}", String::from_utf8_lossy(&screen));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Type `keys` on an empty line; the buffer clink then holds, with
    /// `|` at its cursor.
    fn line_after(&mut self, keys: &str) -> String {
        self.press(keys);
        self.press(CTRL_T);
        let report = self.next_report();
        let colon = report.iter().position(|&b| b == b':').unwrap();
        let cursor: usize = std::str::from_utf8(&report[..colon]).unwrap().parse().unwrap();
        let mut line = report[colon + 1..].to_vec();
        line.insert(cursor - 1, b'|');
        self.press(CLEAR_LINE);
        String::from_utf8_lossy(&line).into_owned()
    }
}

impl Drop for Clink {
    fn drop(&mut self) {
        let _ = self.process.exit(0);
        // cmd.exe holds files in the profile until it is gone.
        let _ = self.process.wait(Some(5000));
    }
}

/// `docs/config-reference.md`, "How shell integration works": runex
/// reads and prints clink's cursor as a count of bytes of the UTF-8
/// line.
#[test]
fn space_after_multibyte_text_keeps_the_line_and_the_cursor() {
    let Some(clink) = clink_exe() else {
        eprintln!("skipping: clink not installed");
        return;
    };
    let mut session = Clink::start(&clink);
    let seen = [
        "gst ".to_string(),
        "echo あ gst".to_string(),
        "echo 🎯 x".to_string(),
        "echo あ && gst ".to_string(),
        format!("echo あx{LEFT} "),
    ]
    .map(|keys| session.line_after(&keys));
    assert_eq!(
        seen,
        [
            "git status |",
            "echo あ gst|",
            "echo 🎯 x|",
            "echo あ && git status |",
            "echo あ |x",
        ]
    );
}
