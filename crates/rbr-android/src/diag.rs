//! The text a crash leaves behind, built without allocation so a fatal signal handler can use it.
//!
//! A signal handler runs on a stack the crashing code may have overflowed, and it may not lock, allocate or
//! format: it writes bytes into a buffer that already exists. The lines are built here, where they can be tested
//! on the host, and written by `crash`.

/// The signals [`crate::crash`] catches, by name.
pub const FATAL: [(i32, &str); 5] = [(4, "SIGILL"), (6, "SIGABRT"), (7, "SIGBUS"), (8, "SIGFPE"), (11, "SIGSEGV")];

/// The name of a caught signal, or `None` for one that is not caught.
pub fn signal_name(signal: i32) -> Option<&'static str> {
    FATAL.iter().find(|(number, _)| *number == signal).map(|(_, name)| *name)
}

/// `F SIGSEGV (11) at 0x0 pc 0x7f9c1234`, the line a fatal signal writes; returns how much of `buffer` it filled.
///
/// `pc` is `None` where the signal context cannot be read, and the line then ends at the fault address.
pub fn fatal_line(buffer: &mut [u8], signal: i32, fault: u64, pc: Option<u64>) -> usize {
    let mut at = 0;
    at += text(buffer, at, b"F ");
    at += text(buffer, at, signal_name(signal).unwrap_or("SIG?").as_bytes());
    at += text(buffer, at, b" (");
    at += number(buffer, at, signal as u64);
    at += text(buffer, at, b") at 0x");
    at += hex(buffer, at, fault);
    if let Some(pc) = pc {
        at += text(buffer, at, b" pc 0x");
        at += hex(buffer, at, pc);
    }
    at += text(buffer, at, b"\n");
    at
}

fn text(buffer: &mut [u8], at: usize, text: &[u8]) -> usize {
    let room = buffer.len().saturating_sub(at).min(text.len());
    buffer[at..at + room].copy_from_slice(&text[..room]);
    room
}

fn number(buffer: &mut [u8], at: usize, mut value: u64) -> usize {
    let mut digits = [0u8; 20];
    let mut len = 0;
    loop {
        digits[len] = b'0' + (value % 10) as u8;
        value /= 10;
        len += 1;
        if value == 0 {
            break;
        }
    }
    let mut written = 0;
    while written < len {
        let step = text(buffer, at + written, &digits[len - 1 - written..len - written]);
        if step == 0 {
            break;
        }
        written += step;
    }
    written
}

fn hex(buffer: &mut [u8], at: usize, value: u64) -> usize {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut digits = [0u8; 16];
    let mut len = 0;
    let mut value = value;
    loop {
        digits[len] = DIGITS[(value & 0xf) as usize];
        value >>= 4;
        len += 1;
        if value == 0 {
            break;
        }
    }
    let mut written = 0;
    while written < len {
        let step = text(buffer, at + written, &digits[len - 1 - written..len - written]);
        if step == 0 {
            break;
        }
        written += step;
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_caught_signals() {
        assert_eq!(signal_name(11), Some("SIGSEGV"));
        assert_eq!(signal_name(6), Some("SIGABRT"));
        assert_eq!(signal_name(9), None);
    }

    #[test]
    fn writes_a_line_a_reader_can_parse() {
        let mut buffer = [0u8; 128];
        let len = fatal_line(&mut buffer, 11, 0, Some(0x7f9c1234));
        assert_eq!(&buffer[..len], b"F SIGSEGV (11) at 0x0 pc 0x7f9c1234\n");
    }

    #[test]
    fn writes_a_line_without_a_context() {
        let mut buffer = [0u8; 128];
        let len = fatal_line(&mut buffer, 6, 0xdeadbeef, None);
        assert_eq!(&buffer[..len], b"F SIGABRT (6) at 0xdeadbeef\n");
    }

    #[test]
    fn stops_at_the_end_of_a_short_buffer() {
        let mut buffer = [0u8; 12];
        let len = fatal_line(&mut buffer, 11, 0, Some(0x1234));
        assert_eq!(len, 12);
        assert_eq!(&buffer[..len], b"F SIGSEGV (1");
    }

    #[test]
    fn writes_large_numbers() {
        let mut buffer = [0u8; 128];
        let len = fatal_line(&mut buffer, 11, u64::MAX, None);
        assert_eq!(&buffer[..len], b"F SIGSEGV (11) at 0xffffffffffffffff\n");
    }
}
