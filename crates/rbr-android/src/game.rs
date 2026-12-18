//! What the game files are, and whether a folder has them.
//!
//! ReRBR reads an installed game in place: the retail `Root\` layout at the top of a folder — `Cars/`, `Maps/`,
//! `misc.rbz`, `audio.dat` — which is what the launcher's disc import writes (`crates/rbr-launcher/src/sources/import.rs`,
//! its `RETAIL` list). A phone cannot read a disc, so the app is pointed at such a folder instead.
//!
//! The check is deliberately shallow: it answers "is this the game, and can one stage and one car be found here",
//! not "is every file of the retail install present". A deeper check would refuse folders that play.

use std::path::{Path, PathBuf};

/// The files a stage and a car cannot do without, relative to the game folder.
///
/// `misc.rbz` holds the shared tables, `audio.dat` the sounds, `Cars/Cars.ini` the car list and `Maps/Tracks.ini`
/// the stage list: without any of them the game cannot be opened, let alone driven.
pub const FILES: [&str; 4] = ["misc.rbz", "audio.dat", "Cars/Cars.ini", "Maps/Tracks.ini"];

/// The folders the content lives in.
pub const DIRS: [&str; 2] = ["Cars", "Maps"];

/// What a folder has, and what it lacks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// The parts that are not there, by their path inside the folder (`Cars/Cars.ini`, `Maps/`).
    pub missing: Vec<String>,
    /// Whether NGP's `physics.rbz` is there: without it the game still opens, with the retail physics.
    pub ngp: bool,
}

impl Report {
    /// Whether the folder can be used as it is.
    pub fn ready(&self) -> bool {
        self.missing.is_empty()
    }

    /// One line for the log and the dialog: what is missing, and whether NGP's physics is there.
    pub fn line(&self) -> String {
        let physics = if self.ngp { "NGP physics: there" } else { "NGP physics: not there (retail physics)" };
        if self.ready() {
            format!("all there, {physics}")
        } else {
            format!("missing {}, {physics}", self.missing.join(", "))
        }
    }
}

/// Checks `folder` for the game files, ignoring case: a copy made on Windows keeps that case.
pub fn check(folder: &Path) -> Report {
    let mut report = Report { missing: Vec::new(), ngp: false };
    for file in FILES {
        if !resolve(folder, file).is_some_and(|path| path.is_file()) {
            report.missing.push(file.to_owned());
        }
    }
    for dir in DIRS {
        if !resolve(folder, dir).is_some_and(|path| path.is_dir()) {
            report.missing.push(format!("{dir}/"));
        }
    }
    report.ngp = resolve(folder, "physics.rbz").is_some_and(|path| path.is_file());
    report
}

/// `folder`'s path for `relative`, matching each part's case: `Cars/cars.ini` is `Cars/Cars.ini` on a phone.
///
/// Whether it is a file or a folder is the caller's question: a folder named `misc.rbz` is not the archive.
pub(crate) fn resolve(folder: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = folder.to_path_buf();
    for part in relative.split('/') {
        let exact = path.join(part);
        if exact.exists() {
            path = exact;
            continue;
        }
        let found = std::fs::read_dir(&path)
            .ok()?
            .filter_map(Result::ok)
            .find(|entry| entry.file_name().to_string_lossy().eq_ignore_ascii_case(part))?;
        path = found.path();
    }
    Some(path)
}

/// What the game's own lists name: the content the menu will offer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lists {
    pub cars: usize,
    pub stages: usize,
    /// The first car's model file and the first stage's name: the player should see their own content named.
    pub first_car: Option<String>,
    pub first_stage: Option<String>,
}

impl Lists {
    /// One line for the log and the overlay: `118 cars, 42 stages`.
    pub fn line(&self) -> String {
        format!("{} cars, {} stages", self.cars, self.stages)
    }
}

/// Reads the car list (`Cars/Cars.ini`) and the stage list (`Maps/Tracks.ini`) of `folder`.
///
/// The counts come from the sections the game itself writes — `[CarNN]` and `[MapNN]` — rather than from a strict
/// parse of every entry, so one damaged car does not hide the rest. A list that cannot be read is an error with the
/// file's name, because "0 cars" and "no car list" are different problems.
pub fn lists(folder: &Path) -> Result<Lists, String> {
    let cars = read_list(folder, "Cars/Cars.ini", "Car")?;
    let stages = read_list(folder, "Maps/Tracks.ini", "Map")?;
    Ok(Lists {
        cars: cars.len(),
        stages: stages.len(),
        first_car: cars.first().cloned(),
        first_stage: stages.first().cloned(),
    })
}

/// The names of the `prefix`-numbered sections in `relative`, the first section's name value first.
fn read_list(folder: &Path, relative: &str, prefix: &str) -> Result<Vec<String>, String> {
    let path = resolve(folder, relative).ok_or_else(|| format!("{relative} is not there"))?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{relative}: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    let sections = rbr_formats::ini::parse(&text).map_err(|e| format!("{relative}: {e:?}"))?;
    let mut names = Vec::new();
    for section in &sections {
        let numbered = section
            .name
            .strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
        if !numbered {
            continue;
        }
        let name = section
            .get("StageName")
            .or_else(|| section.get("TrackName"))
            .or_else(|| section.get("FileName"))
            .unwrap_or(&section.name);
        names.push(name.to_owned());
    }
    Ok(names)
}

/// The one answer the start screen reads: `ok` or `missing`, the detail, and the folder — one per line.
///
/// A line-per-field string rather than JSON: it crosses one JNI call and is read by one screen, and a format that
/// cannot be half-parsed is worth more here than a parser.
pub fn summary(report: &Report, lists: Option<&Lists>) -> String {
    let state = if report.ready() { "ok" } else { "missing" };
    let mut detail = report.line();
    if let Some(lists) = lists {
        detail.push_str("; ");
        detail.push_str(&lists.line());
    }
    format!("{state}\n{detail}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of this test's own, emptied first: the tests run in parallel.
    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rbr-android-game-{name}"));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a temp folder");
        path
    }

    fn write(folder: &Path, relative: &str) {
        let path = folder.join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(path, b"x").expect("a file");
    }

    fn full(name: &str) -> PathBuf {
        let folder = folder(name);
        for file in FILES {
            write(&folder, file);
        }
        folder
    }

    #[test]
    fn a_full_folder_is_ready() {
        let report = check(&full("full"));
        assert!(report.ready(), "{:?}", report.missing);
        assert!(!report.ngp);
        assert!(report.line().contains("all there"), "{}", report.line());
    }

    #[test]
    fn an_empty_folder_lists_everything_it_lacks() {
        let report = check(&folder("empty"));
        assert!(!report.ready());
        assert_eq!(report.missing, ["misc.rbz", "audio.dat", "Cars/Cars.ini", "Maps/Tracks.ini", "Cars/", "Maps/"]);
    }

    #[test]
    fn one_missing_file_is_named_alone() {
        let folder = full("one-missing");
        std::fs::remove_file(folder.join("audio.dat")).expect("removed");
        assert_eq!(check(&folder).missing, ["audio.dat"]);
    }

    #[test]
    fn the_case_of_a_copy_from_windows_does_not_matter() {
        let folder = folder("case");
        write(&folder, "MISC.RBZ");
        write(&folder, "Audio.DAT");
        write(&folder, "cars/CARS.INI");
        write(&folder, "MAPS/tracks.INI");
        assert!(check(&folder).ready(), "{:?}", check(&folder).missing);
    }

    #[test]
    fn ngp_physics_is_reported_but_not_required() {
        let folder = full("ngp");
        write(&folder, "physics.rbz");
        let report = check(&folder);
        assert!(report.ready());
        assert!(report.ngp);
        assert!(report.line().contains("NGP physics: there"), "{}", report.line());
    }

    #[test]
    fn the_lists_count_the_games_own_sections() {
        let folder = full("lists");
        write(&folder, "Cars/Cars.ini");
        std::fs::write(
            folder.join("Cars/Cars.ini"),
            "[Car01]\nFileName = impreza.sgc\n\n[Car02]\nFileName = focus.sgc\n",
        )
        .expect("a car list");
        std::fs::write(
            folder.join("Maps/Tracks.ini"),
            "[Map54]\nStageName = SS1\nTrackName = Maps\\track-54\n\n[Map55]\nStageName = SS2\n",
        )
        .expect("a stage list");
        let lists = lists(&folder).expect("both lists read");
        assert_eq!(lists.cars, 2);
        assert_eq!(lists.stages, 2);
        assert_eq!(lists.first_car.as_deref(), Some("impreza.sgc"));
        assert_eq!(lists.first_stage.as_deref(), Some("SS1"));
        assert_eq!(lists.line(), "2 cars, 2 stages");
    }

    #[test]
    fn a_missing_list_names_the_file() {
        let folder = full("no-cars");
        std::fs::remove_file(folder.join("Cars/Cars.ini")).expect("removed");
        let error = lists(&folder).expect_err("no car list");
        assert!(error.contains("Cars/Cars.ini"), "{error}");
    }

    #[test]
    fn the_start_screens_answer_says_ok_or_missing() {
        let ready = Report { missing: Vec::new(), ngp: true };
        let lists = Lists { cars: 118, stages: 42, first_car: None, first_stage: None };
        assert_eq!(summary(&ready, Some(&lists)), "ok\nall there, NGP physics: there; 118 cars, 42 stages\n");

        let empty = Report { missing: vec!["misc.rbz".to_owned()], ngp: false };
        let answer = summary(&empty, None);
        assert!(answer.starts_with("missing\n"), "{answer}");
        assert!(answer.contains("misc.rbz"), "{answer}");
    }

    #[test]
    fn a_file_where_a_folder_should_be_is_not_a_folder() {
        let folder = full("file-not-folder");
        std::fs::remove_dir_all(folder.join("Maps")).expect("removed");
        write(&folder, "Maps");
        assert_eq!(check(&folder).missing, ["Maps/Tracks.ini", "Maps/"]);
    }
}
