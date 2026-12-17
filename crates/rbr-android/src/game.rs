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
fn resolve(folder: &Path, relative: &str) -> Option<PathBuf> {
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
    fn a_file_where_a_folder_should_be_is_not_a_folder() {
        let folder = full("file-not-folder");
        std::fs::remove_dir_all(folder.join("Maps")).expect("removed");
        write(&folder, "Maps");
        assert_eq!(check(&folder).missing, ["Maps/Tracks.ini", "Maps/"]);
    }
}
