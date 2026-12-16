//! Where the app's log goes: logcat, and a file in the app's own folder that outlives a crash.
//!
//! Nothing here needs a storage permission: the folder is the app's sandbox, which only this app can read. The
//! launcher's screen shows the file and shares it (milestone 2, `PORTING.md`).

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// The file's name in the app's `logs` folder.
pub const CRASH_LOG: &str = "crash.log";

/// The tag logcat shows these lines under.
const TAG: &str = "ReRBR";
/// logcat's priorities (`android/log.h`).
const INFO: i32 = 4;
const ERROR: i32 = 6;

static FILE: OnceLock<Mutex<File>> = OnceLock::new();

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::os::raw::c_char, text: *const std::os::raw::c_char) -> i32;
}

/// Starts the log: `crash.log` in `dir`/logs, and logcat under [`TAG`].
pub fn init(dir: &Path) {
    let logs = dir.join("logs");
    if let Err(e) = std::fs::create_dir_all(&logs) {
        logcat(ERROR, &format!("no log folder {}: {e}", logs.display()));
        return;
    }
    match OpenOptions::new().create(true).append(true).open(logs.join(CRASH_LOG)) {
        Ok(file) => {
            let _ = FILE.set(Mutex::new(file));
        }
        Err(e) => logcat(ERROR, &format!("no log file: {e}")),
    }
}

/// A line of the run: logcat and the file.
pub fn info(text: &str) {
    logcat(INFO, text);
    append("I", text);
}

/// A line of a failure: logcat and the file.
pub fn error(text: &str) {
    logcat(ERROR, text);
    append("E", text);
}

/// Every panic to logcat and the file, with where it happened and a backtrace, before the default hook's message.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        error(&format!("PANIC at {info}\n{backtrace}"));
        previous(info);
    }));
}

fn append(level: &str, text: &str) {
    let Some(file) = FILE.get() else { return };
    if let Ok(mut file) = file.lock() {
        let _ = writeln!(file, "{level} {text}");
        let _ = file.flush();
    }
}

fn logcat(priority: i32, text: &str) {
    let (Ok(tag), Ok(line)) = (CString::new(TAG), CString::new(text)) else { return };
    // SAFETY: both strings live until the call returns, and liblog only reads them.
    unsafe { __android_log_write(priority, tag.as_ptr(), line.as_ptr()) };
}
