//! Fatal signals: the crashes a Rust panic hook never sees.
//!
//! A segfault, a bus error, an abort from the C library or the GPU driver, an illegal instruction: the process is
//! gone before any Rust code runs again, so the only place to write the log is the signal handler. It runs on its
//! own stack (the crashing one may be the broken thing), writes one line with a plain `write` and no allocation,
//! and then lets the signal kill the process the normal way, so the system still records its own tombstone.

use std::ffi::c_void;
use std::fs::OpenOptions;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::diag;

/// The file the handler writes to; -1 until [`install`] opens it.
static FD: AtomicI32 = AtomicI32::new(-1);

/// The handler's own stack, for a crash that overflowed the thread's.
const ALT_STACK_SIZE: usize = 64 * 1024;

#[repr(align(16))]
struct AltStack(
    // Only read through a pointer, by the handler this module installs.
    #[allow(dead_code)] [u8; ALT_STACK_SIZE],
);

static mut ALT_STACK: AltStack = AltStack([0; ALT_STACK_SIZE]);

/// Starts catching the fatal signals, writing their one line to `path`.
///
/// A file that cannot be opened leaves the signals alone: a crash without a log is still a crash the system reports.
pub fn install(path: &Path) {
    let Ok(file) = OpenOptions::new().create(true).append(true).open(path) else { return };
    FD.store(file.as_raw_fd(), Ordering::Relaxed);
    std::mem::forget(file);

    // SAFETY: the stack lives for the whole process, and the handler only touches it, the fd and its own buffer.
    unsafe {
        let stack = std::ptr::addr_of_mut!(ALT_STACK) as *mut c_void;
        let alt = libc::stack_t { ss_sp: stack, ss_flags: 0, ss_size: ALT_STACK_SIZE };
        libc::sigaltstack(&alt, std::ptr::null_mut());

        for (signal, _) in diag::FATAL {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handler as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// Writes the line, then lets the default action kill the process.
extern "C" fn handler(signal: libc::c_int, info: *mut libc::siginfo_t, context: *mut c_void) {
    let fd = FD.load(Ordering::Relaxed);
    if fd >= 0 {
        let fault = if info.is_null() {
            0
        } else {
            // SAFETY: the kernel passes a `siginfo_t` for `SA_SIGINFO` signals, and `si_addr` is only read for those.
            unsafe { (*info).si_addr() as usize as u64 }
        };
        let mut buffer = [0u8; 96];
        let len = diag::fatal_line(&mut buffer, signal, fault, program_counter(context));
        // SAFETY: a plain write of a buffer the handler owns, which is what a signal handler may do.
        unsafe { libc::write(fd, buffer.as_ptr() as *const c_void, len) };
    }
    // SAFETY: restoring the default action and re-raising is how a handler reports a fatal signal.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
}

/// Where the fault happened, when the architecture's context says so.
#[cfg(target_arch = "aarch64")]
fn program_counter(context: *mut c_void) -> Option<u64> {
    if context.is_null() {
        return None;
    }
    // SAFETY: `SA_SIGINFO` passes a `ucontext_t` for the thread that crashed.
    Some(unsafe { (*context.cast::<libc::ucontext_t>()).uc_mcontext.pc })
}

/// Where the fault happened, on the architectures whose context layout this does not read.
#[cfg(not(target_arch = "aarch64"))]
fn program_counter(_context: *mut c_void) -> Option<u64> {
    None
}
