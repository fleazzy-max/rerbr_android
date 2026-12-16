//! `settings.txt`: one `key = value` per line, read at every start.
//!
//! It is how a phone is configured without a rebuild: the requester only has a phone, so a setting that needs a new
//! APK is a setting that does not exist.

/// The value of `key`, with the spaces around both sides of the `=` removed.
pub fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case(key))
        .map(|(_, value)| value.trim())
}

/// Whether `key` is on: `1`, `true`, `yes` or `on`.
pub fn flag(text: &str, key: &str) -> bool {
    value(text, key).is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_value_by_key() {
        let text = "quality = low\ncrash_test = 1\n";
        assert_eq!(value(text, "quality"), Some("low"));
        assert_eq!(value(text, "CRASH_TEST"), Some("1"));
        assert_eq!(value(text, "missing"), None);
        assert_eq!(value("no equals sign", "quality"), None);
    }

    #[test]
    fn reads_a_flag() {
        assert!(flag("crash_test = 1", "crash_test"));
        assert!(flag("crash_test = YES", "crash_test"));
        assert!(!flag("crash_test = 0", "crash_test"));
        assert!(!flag("crash_test = maybe", "crash_test"));
        assert!(!flag("quality = low", "crash_test"));
    }
}
