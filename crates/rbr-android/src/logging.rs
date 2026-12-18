//! Where the app's log goes: logcat, and two files that outlive a crash.
//!
//! The same lines go to the app's own folder and to `Android/media/<package>/logs`, which a file manager can open
//! and share. Nothing here needs a storage permission. See `paths` for why the second folder is where it is.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The file's name in each `logs` folder.
pub const CRASH_LOG: &str = "crash.log";

/// The tag logcat shows these lines under.
const TAG: &str = "ReRBR";
/// logcat's priorities (`android/log.h`).
const INFO: i32 = 4;
const ERROR: i32 = 6;

/// The log files, in the order lines are written to them.
static FILES: OnceLock<Vec<(PathBuf, Mutex<File>)>> = OnceLock::new();

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::os::raw::c_char, text: *const std::os::raw::c_char) -> i32;
}

/// The files a run writes to.
#[derive(Debug, Default)]
pub struct LogFiles {
    /// The file in the app's own folder.
    pub private: Option<PathBuf>,
    /// The file a file manager can open, when the phone has one.
    pub shared: Option<PathBuf>,
}

/// Starts the log: `crash.log` in `logs`, and in `shared` when the phone has a folder a file manager can reach.
///
/// A log bigger than this is rotated at the next start.
const MAX_BYTES: u64 = 256 * 1024;

/// A folder that cannot be opened is a line in the other log, never a failure: the app runs without its log.
pub fn init(logs: &Path, shared: Option<&Path>) -> LogFiles {
    let mut opened = Vec::new();
    let mut files = LogFiles::default();
    for dir in std::iter::once(logs).chain(shared) {
        if let Err(e) = std::fs::create_dir_all(dir) {
            logcat(ERROR, &format!("no log folder {}: {e}", dir.display()));
            continue;
        }
        let path = dir.join(CRASH_LOG);
        // One previous copy is kept and the rest is dropped, so a phone that has been running for months still has a
        // log a file manager can open rather than a file too big to mail.
        if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
            let _ = std::fs::rename(&path, dir.join(format!("{CRASH_LOG}.1")));
        }
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(file) => opened.push((path.clone(), Mutex::new(file))),
            Err(e) => logcat(ERROR, &format!("no log file in {}: {e}", dir.display())),
        }
        if path.exists() {
            if files.private.is_none() {
                files.private = Some(path);
            } else {
                files.shared = Some(path);
            }
        }
    }
    let _ = FILES.set(opened);
    files
}

/// A line of the run: logcat and both files.
pub fn info(text: &str) {
    logcat(INFO, text);
    append("I", text);
}

/// A line of a failure: logcat and both files.
pub fn error(text: &str) {
    logcat(ERROR, text);
    append("E", text);
}

/// Every panic to logcat and the files, with where it happened and a backtrace, before the default hook's message.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        error(&format!("PANIC at {info}\n{backtrace}"));
        previous(info);
    }));
}

fn append(level: &str, text: &str) {
    let Some(files) = FILES.get() else { return };
    for (_, file) in files {
        if let Ok(mut file) = file.lock() {
            let _ = writeln!(file, "{level} {text}");
            let _ = file.flush();
        }
    }
}

fn logcat(priority: i32, text: &str) {
    let (Ok(tag), Ok(line)) = (CString::new(TAG), CString::new(text)) else { return };
    // SAFETY: both strings live until the call returns, and liblog only reads them.
    unsafe { __android_log_write(priority, tag.as_ptr(), line.as_ptr()) };
}
