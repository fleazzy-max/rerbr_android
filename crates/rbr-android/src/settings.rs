//! `settings.txt`: one `key = value` per line, read at every start.
//!
//! It is how a phone is configured without a rebuild: the requester only has a phone, so a setting that needs a new
//! APK is a setting that does not exist.

/// What a first run writes where a file manager can reach it, so the file can be found and edited on the phone.
///
/// Every line is a comment: the app's own choice stands until a line is uncommented.
pub const TEMPLATE: &str = "\
# ReRBR settings. Uncomment a line, edit it, then restart the app.

# quality = low       low, medium or high; without it the level comes from the GPU
# game = /storage/emulated/0/Games/Richard Burns Rally    the folder holding Cars/ and Maps/
# stage_camera = 1.0  how far behind the stage start the eye sits: 0.25 close, 4 far, 1 is six metres
# physics = off       keep the app's own bicycle model instead of the game's own physics
# tyre = 0            the physics' tyre: 0-2 tarmac, 3-5 gravel, 6 snow (default: the game's table by map number)
# step = 7            the physics step in ms, 1-20 (default: the physics' own, NGP's 1/720 s); 7 is retail RBR's
# crash_test = 1      raises SIGSEGV two seconds after the first frame, to check the crash log
# present = fifo      fifo (vsync), mailbox or immediate; the last two are for measuring, not for playing
";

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

/// Whether `key` is explicitly off: `0`, `false`, `no` or `off`. A key that is not there is not off.
pub fn off(text: &str, key: &str) -> bool {
    value(text, key).is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off"))
}

/// `stage_camera`: how far behind the stage's start pose the eye sits, as a multiple of [`crate::stage::BACK_OFF`],
/// within [`crate::stage::FRAMING_RANGE`].
///
/// A missing, unreadable, non-finite or out-of-range value is the default, never a camera the phone cannot use. The
/// file is read at every start, so editing it and reopening the app is enough to change the view.
pub fn stage_camera(text: &str) -> f32 {
    value(text, "stage_camera")
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .map_or(crate::stage::FRAMING, |value| {
            value.clamp(*crate::stage::FRAMING_RANGE.start(), *crate::stage::FRAMING_RANGE.end())
        })
}

/// `tyre = 0` in `settings.txt`: the tyre the game's physics races on, `0`-`2` tarmac, `3`-`5` gravel, `6` snow.
///
/// The game's own table picks it from the stage's map number (`boot::surface`), which is retail RBR's numbering: an RSF
/// or BTB install may number its stages differently, and a snow tyre on tarmac slides everywhere. This is the way to
/// test another surface without a rebuild; a missing or out-of-range value keeps the table's choice.
pub fn tyre(text: &str) -> Option<u32> {
    value(text, "tyre").and_then(|value| value.trim().parse::<u32>().ok()).filter(|tyre| *tyre <= 6)
}

/// `step = 7` in `settings.txt`: the physics step in milliseconds, over the one the image sets itself.
///
/// NGP's `MaxTimeStep` is 1/720 s, five times the steps retail 1.02's 7 ms takes for the same game second, and a phone
/// that cannot afford 720 steps a second runs in slow motion. A longer step is fewer steps: the price is the physics'
/// fidelity, which is why the line at boot says which step is in use. A missing, unreadable or out-of-range value keeps
/// the image's own, and 1-20 ms is what [`rbr_standalone::live::Live::set_step`] accepts.
pub fn step(text: &str) -> Option<f32> {
    let ms = value(text, "step")?.trim().parse::<f32>().ok()?;
    (ms.is_finite() && (1.0..=20.0).contains(&ms)).then_some(ms / 1000.0)
}

/// `stage = track-24_O` in `settings.txt`: the stage to read instead of the list's first.
pub fn stage(text: &str) -> Option<String> {
    value(text, "stage").map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// `survey = on` in `settings.txt`: walk every archive in the install and log what it holds. Off by default, because it
/// opens 88 archives and nothing slow may run before the first frame.
pub fn survey(text: &str) -> bool {
    value(text, "survey").is_some_and(|value| value.trim().eq_ignore_ascii_case("on"))
}

/// The present mode `present = …` asks for: `fifo` (the default and what every build so far used), `mailbox` or
/// `immediate`.
///
/// A steady 30 fps on a 60 Hz screen is what fifo gives a frame that takes between 16.7 and 33.3 ms, so the mode has
/// to be changeable from the phone to find out which it is. The default stays fifo: an uncapped mode is an experiment,
/// not a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Present {
    Fifo,
    Mailbox,
    Immediate,
}

pub fn present(text: &str) -> Option<Present> {
    match value(text, "present")?.to_ascii_lowercase().as_str() {
        "fifo" | "vsync" => Some(Present::Fifo),
        "mailbox" => Some(Present::Mailbox),
        "immediate" | "none" => Some(Present::Immediate),
        _ => None,
    }
}

/// `text` with `key` set to `value`: its line replaced, or the line added at the end.
///
/// Comments and every other line are kept as they are, so a file the player edited by hand stays readable.
pub fn set(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {value}");
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    match lines
        .iter()
        .position(|existing| existing.split_once('=').is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(key)))
    {
        Some(index) => lines[index] = line,
        None => lines.push(line),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_is_milliseconds_between_1_and_20() {
        assert_eq!(super::step("step = 7"), Some(0.007));
        assert_eq!(super::step("step = 3.5"), Some(0.0035));
        assert_eq!(super::step("step=20"), Some(0.020));
        assert_eq!(super::step("step = 0.5"), None, "under a millisecond is not a step");
        assert_eq!(super::step("step = 21"), None, "over 20 ms is not a step");
        assert_eq!(super::step("step = fast"), None);
        assert_eq!(super::step(""), None, "nothing says the image's own step");
    }

    #[test]
    fn the_tyre_is_a_number_from_0_to_6_or_the_tables_choice() {
        assert_eq!(tyre("tyre = 0\n"), Some(0));
        assert_eq!(tyre("tyre = 6"), Some(6));
        assert_eq!(tyre("tyre=4 "), Some(4), "spaces are the file's, not the value's");
        assert_eq!(tyre("tyre = 7"), None, "there is no tyre seven: the game's own table picks");
        assert_eq!(tyre("tyre = snow"), None);
        assert_eq!(tyre("tyre = -1"), None);
        assert_eq!(tyre(""), None);
    }

    #[test]
    fn reads_a_value_by_key() {
        let text = "quality = low\ncrash_test = 1\n";
        assert_eq!(value(text, "quality"), Some("low"));
        assert_eq!(value(text, "CRASH_TEST"), Some("1"));
        assert_eq!(value(text, "missing"), None);
        assert_eq!(value("no equals sign", "quality"), None);
    }

    #[test]
    fn the_template_sets_nothing() {
        assert_eq!(value(TEMPLATE, "quality"), None);
        assert!(!flag(TEMPLATE, "crash_test"), "a commented line is not a setting");
    }

    #[test]
    fn setting_a_key_replaces_its_line_and_keeps_the_rest() {
        let text = "# a comment\nquality = low\ngame = /old\n";
        let out = set(text, "game", "/new");
        assert_eq!(out, "# a comment\nquality = low\ngame = /new\n");
        assert_eq!(value(&out, "quality"), Some("low"), "the other settings survive");
        assert!(out.contains("# a comment"), "comments survive");
    }

    #[test]
    fn setting_a_key_adds_the_line_when_it_is_not_there() {
        let out = set("# ReRBR settings.\n", "game", "/storage/emulated/0/RBR");
        assert_eq!(value(&out, "game"), Some("/storage/emulated/0/RBR"));
        assert!(out.starts_with("# ReRBR settings."), "the header stays first");
        assert!(out.ends_with('\n'), "a text file ends with a newline");
    }

    #[test]
    fn setting_a_key_matches_its_case() {
        let out = set("GAME = /old\n", "game", "/new");
        assert_eq!(out, "game = /new\n", "the line is rewritten in the app's spelling");
    }

    #[test]
    fn reads_off_either_way() {
        assert!(off("hud = off", "hud"));
        assert!(off("hud = 0", "hud"));
        assert!(!off("hud = on", "hud"));
        assert!(!off("", "hud"), "a missing key leaves the overlay on");
    }

    #[test]
    fn reads_a_flag() {
        assert!(flag("crash_test = 1", "crash_test"));
        assert!(flag("crash_test = YES", "crash_test"));
        assert!(!flag("crash_test = 0", "crash_test"));
        assert!(!flag("crash_test = maybe", "crash_test"));
        assert!(!flag("quality = low", "crash_test"));
    }

    #[test]
    fn the_stage_camera_has_a_safe_default_and_bounds() {
        assert_eq!(stage_camera(""), crate::stage::FRAMING, "no key is the default");
        assert_eq!(stage_camera("# stage_camera = 3.0"), crate::stage::FRAMING, "a comment is not a setting");
        assert_eq!(stage_camera("stage_camera = 2"), 2.0);
        assert_eq!(stage_camera("STAGE_CAMERA = 0.5"), 0.5);
        assert_eq!(stage_camera("stage_camera = nope"), crate::stage::FRAMING);
        assert_eq!(stage_camera("stage_camera = 0.01"), *crate::stage::FRAMING_RANGE.start());
        assert_eq!(stage_camera("stage_camera = 99"), *crate::stage::FRAMING_RANGE.end());
        assert_eq!(stage_camera("stage_camera = NaN"), crate::stage::FRAMING);
        assert_eq!(stage_camera("stage_camera = inf"), crate::stage::FRAMING);
    }

    #[test]
    fn the_survey_is_off_unless_settings_ask_for_it() {
        assert!(!survey("hud = on"));
        assert!(!survey("survey = off"));
        assert!(survey("survey = on"));
        assert!(survey("survey = ON"));
    }

    #[test]
    fn the_stage_setting_names_a_stage() {
        assert_eq!(stage("stage = track-24_O").as_deref(), Some("track-24_O"));
        assert_eq!(stage("hud = on"), None);
        assert_eq!(stage("stage =   "), None);
    }

    #[test]
    fn the_present_mode_is_fifo_unless_the_file_asks_otherwise() {
        assert_eq!(present(""), None);
        assert_eq!(present("present = fifo"), Some(Present::Fifo));
        assert_eq!(present("present = vsync"), Some(Present::Fifo));
        assert_eq!(present("present = MAILBOX"), Some(Present::Mailbox));
        assert_eq!(present("present = immediate"), Some(Present::Immediate));
        assert_eq!(present("present = none"), Some(Present::Immediate));
        assert_eq!(present("present = nonsense"), None, "an unknown word is the default, not a crash");
    }
}
