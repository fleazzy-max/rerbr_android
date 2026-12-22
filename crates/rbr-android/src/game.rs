//! What the game files are, and whether a folder has them.
//!
//! ReRBR reads an installed game in place: the retail `Root\` layout at the top of a folder — `Cars/`, `Maps/`,
//! `misc.rbz`, `audio.dat` — which is what the launcher's disc import writes (`crates/rbr-launcher/src/sources/import.rs`,
//! its `RETAIL` list). A phone cannot read a disc, so the app is pointed at such a folder instead.
//!
//! The check is deliberately shallow: it answers "is this the game, and can one stage and one car be found here",
//! not "is every file of the retail install present". A deeper check would refuse folders that play.

use std::io::Read;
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
    /// Whether the NGP plugin the port's physics reads is there: its DLL at the version the port is verified for, and
    /// its `physics.rbz`. Without them the game still opens and drives, with the app's own model.
    pub ngp: bool,
    /// What [`ngp`](Self::ngp) found or missed, for the line: `7.4.778's DLL and physics.rbz`, `no Plugins/NGP.dll`.
    pub ngp_why: String,
}

impl Report {
    /// Whether the folder can be used as it is.
    pub fn ready(&self) -> bool {
        self.missing.is_empty()
    }

    /// One line for the log and the dialog: what is missing, and whether NGP's physics is there.
    pub fn line(&self) -> String {
        let physics = if self.ngp {
            format!("NGP physics: there ({})", self.ngp_why)
        } else {
            format!("NGP physics: not there (retail physics: {})", self.ngp_why)
        };
        if self.ready() {
            format!("all there, {physics}")
        } else {
            format!("missing {}, {physics}", self.missing.join(", "))
        }
    }
}

/// Checks `folder` for the game files, ignoring case: a copy made on Windows keeps that case.
pub fn check(folder: &Path) -> Report {
    let mut report = Report { missing: Vec::new(), ngp: false, ngp_why: String::new() };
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
    (report.ngp, report.ngp_why) = ngp(folder);
    report
}

/// Whether `folder` has the NGP the port reads: `Plugins/NGP.dll` at the one version its tables are verified for, and
/// a `physics.rbz` that is NGP's. Any `physics.rbz` is not NGP's — the retail one is the same name.
fn ngp(folder: &Path) -> (bool, String) {
    let Some(dll) = resolve(folder, "Plugins/NGP.dll") else {
        return (false, "no Plugins/NGP.dll".to_owned());
    };
    let Ok(bytes) = std::fs::read(&dll) else {
        return (false, format!("{}: unreadable", dll.display()));
    };
    let Some(version) = rbr_formats::ngp::version(&bytes) else {
        let found = rbr_formats::ngp::compat::version_string(&bytes, "FileVersion").unwrap_or_default();
        return (false, format!("NGP.dll is {found}, not the 7.4.778 the port reads"));
    };
    match resolve(folder, "physics.rbz") {
        None => (false, format!("NGP.dll {version}, but no physics.rbz")),
        Some(archive) if !is_ngp_archive(&archive) => (false, format!("NGP.dll {version}, but physics.rbz is retail")),
        Some(_) => (true, format!("{version}'s DLL and its physics.rbz")),
    }
}

/// Whether the `physics.rbz` at `path` is NGP's: its `Physics/physics.lsp` sets `PhysicsRevision_NGP`.
fn is_ngp_archive(path: &Path) -> bool {
    let marker = b"PhysicsRevision_NGP";
    let Ok(mut zip) = rbr_formats::rbz::open(path) else { return false };
    let Ok(mut file) = rbr_formats::rbz::by_name(&mut zip, "Physics/physics.lsp") else { return false };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).is_ok() && bytes.windows(marker.len()).any(|window| window == marker)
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
    /// The first car's model file and the first stage's file name: what a reader needs to open them.
    pub first_car: Option<String>,
    pub first_stage: Option<String>,
    /// The first stage's `StageName`, when `Tracks.ini` has one: the name a player should read.
    pub first_stage_name: Option<String>,
    /// Every stage's file name, and the name a player reads for it (`None` when `Tracks.ini` has no `StageName`).
    pub stage_ids: Vec<String>,
    pub stage_names: Vec<Option<String>>,
}

impl Lists {
    /// One line for the log and the overlay: `118 cars, 42 stages`.
    pub fn line(&self) -> String {
        format!("{} cars, {} stages", self.cars, self.stages)
    }

    /// The first stage as a player should read it: its own `StageName` when `Tracks.ini` has one, else the track name
    /// its files are under (`track-4` for `Maps\track-4`).
    ///
    /// The two are different things and the difference is the point: `Maps\track-4` is a path the readers use, and
    /// `track-4` is what is left of it once the install's spelling is taken off.
    pub fn stage_display(&self) -> Option<String> {
        let stage = self.first_stage.as_deref()?;
        Some(self.first_stage_name.clone().unwrap_or_else(|| rbr_formats::stage_files::name(stage).to_owned()))
    }
}

/// Reads the car list (`Cars/Cars.ini`) and the stage list (`Maps/Tracks.ini`) of `folder`.
///
/// The counts come from the sections the game itself writes — `[CarNN]` and `[MapNN]` — rather than from a strict
/// parse of every entry, so one damaged car does not hide the rest. A list that cannot be read is an error with the
/// file's name, because "0 cars" and "no car list" are different problems.
pub fn lists(folder: &Path) -> Result<Lists, String> {
    let cars = read_list(folder, "Cars/Cars.ini", "Car")?;
    let stages = read_entries(folder, "Maps/Tracks.ini", "Map")?;
    Ok(Lists {
        cars: cars.len(),
        stages: stages.len(),
        first_car: cars.first().cloned(),
        // The file name, not the display name: `SS1` is what a player reads and `Maps\track-54` is what opens.
        first_stage: stages.first().map(|(id, _)| id.clone()),
        first_stage_name: stages.first().and_then(|(_, display)| display.clone()),
        stage_ids: stages.iter().map(|(id, _)| id.clone()).collect(),
        stage_names: stages.iter().map(|(_, display)| display.clone()).collect(),
    })
}

/// A value as the game means it: trimmed, and without the quotes an install may put round it.
///
/// The A04e's own `Tracks.ini` says `TrackName = "Maps\track-4"`, and the quote went into the file name the reader
/// asked for — `track-4".sgc` — so the stage was never found. Every list value goes through this.
pub fn clean(raw: &str) -> String {
    let trimmed = raw.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| trimmed.strip_prefix('\'').and_then(|rest| rest.strip_suffix('\'')))
        .unwrap_or(trimmed);
    unquoted.trim().to_owned()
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
        names.push(clean(name));
    }
    Ok(names)
}

/// The numbered sections of `relative` as `(the name a reader opens, the name a player reads)`.
///
/// The first is `FileName`, else `TrackName`, else the section name — a value that names a file. The second is
/// `StageName` alone, which names a stage and nothing else. Reading a stage by its `StageName` was a fault: `SS1.sgc`
/// does not exist, `track-54.sgc` does.
fn read_entries(folder: &Path, relative: &str, prefix: &str) -> Result<Vec<(String, Option<String>)>, String> {
    let path = resolve(folder, relative).ok_or_else(|| format!("{relative} is not there"))?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{relative}: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    let sections = rbr_formats::ini::parse(&text).map_err(|e| format!("{relative}: {e:?}"))?;
    let mut entries = Vec::new();
    for section in &sections {
        let numbered = section
            .name
            .strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
        if !numbered {
            continue;
        }
        let display = section.get("StageName").map(clean);
        let id = section
            .get("FileName")
            .or_else(|| section.get("TrackName"))
            .map(clean)
            .unwrap_or_else(|| clean(&section.name));
        entries.push((id, display));
    }
    Ok(entries)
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

    /// A `physics.rbz` holding `Physics/physics.lsp` with `lsp`, at `folder/name`.
    fn physics_archive(folder: &Path, name: &str, lsp: &str) -> PathBuf {
        use std::io::Write;
        let path = folder.join(name);
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).expect("a file"));
        writer.start_file("Physics/physics.lsp", zip::write::SimpleFileOptions::default()).expect("an entry");
        writer.write_all(lsp.as_bytes()).expect("the lsp");
        writer.finish().expect("finished");
        path
    }

    #[test]
    fn an_ngp_archive_is_recognised_by_its_revision() {
        let folder = folder("ngp-archive");
        let ngp = physics_archive(&folder, "ngp.rbz", "PhysicsRevision_NGP 778\n");
        assert!(is_ngp_archive(&ngp), "{}", ngp.display());
        let retail = physics_archive(&folder, "retail.rbz", "PhysicsRevision 1\n");
        assert!(!is_ngp_archive(&retail), "{}", retail.display());
    }

    #[test]
    fn a_retail_folder_has_no_ngp_whatever_its_physics_archive() {
        let folder = full("ngp-retail");
        write(&folder, "physics.rbz");
        let report = check(&folder);
        assert!(report.ready());
        assert!(!report.ngp, "{}", report.ngp_why);
        assert!(report.ngp_why.contains("no Plugins/NGP.dll"), "{}", report.ngp_why);
        assert!(report.line().contains("not there (retail physics:"), "{}", report.line());
    }

    #[test]
    fn a_dll_of_another_version_is_named_as_such() {
        let folder = full("ngp-version");
        write(&folder, "Plugins/NGP.dll");
        let (ngp, why) = ngp(&folder);
        assert!(!ngp);
        assert!(why.contains("not the 7.4.778"), "{why}");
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
        // The file name for the readers, the stage name for the player.
        assert_eq!(lists.first_stage.as_deref(), Some("Maps\\track-54"));
        assert_eq!(lists.first_stage_name.as_deref(), Some("SS1"));
        assert_eq!(lists.stage_display().as_deref(), Some("SS1"));
        assert_eq!(lists.line(), "2 cars, 2 stages");
    }

    #[test]
    fn a_quoted_value_is_read_without_its_quotes() {
        // The A04e's own spelling: the quotes went into the file name and the stage was never found.
        let folder = folder("quoted");
        write(&folder, "Cars/Cars.ini");
        std::fs::create_dir_all(folder.join("Maps")).expect("a maps folder");
        std::fs::write(
            folder.join("Maps/Tracks.ini"),
            "[Map40]\nTrackName = \"Maps\\track-4\"\n\n[Map41]\nStageName = \"  Quoted Name  \"\nFileName = \"track-41_O\"\n",
        )
        .expect("a stage list");
        let lists = lists(&folder).expect("the stage list reads");
        assert_eq!(lists.first_stage.as_deref(), Some("Maps\\track-4"));
        assert_eq!(lists.stage_display().as_deref(), Some("track-4"));
        assert_eq!(clean("\"  spaced  \""), "spaced");
        assert_eq!(clean("plain"), "plain");
        assert_eq!(clean("  plain  "), "plain");
        assert_eq!(clean("\'single\'"), "single");
    }

    #[test]
    fn no_list_value_keeps_a_quote_or_a_stray_space() {
        for raw in ["\"Maps\\track-4\"", "  \"track-4\"  ", "'track-4'", "\"\"", "track-4", " Maps\\track-4 "] {
            let cleaned = clean(raw);
            assert!(!cleaned.contains('"'), "{cleaned:?} from {raw:?} kept a quote");
            assert_eq!(cleaned, cleaned.trim(), "{cleaned:?} from {raw:?} kept a space at an end");
        }
    }

    #[test]
    fn a_stage_without_a_stage_name_is_named_by_its_track() {
        // The A04e's own install: `Tracks.ini` gave `Maps\track-4` and no `StageName`, so the player saw the path.
        let folder = folder("stage-display");
        write(&folder, "Cars/Cars.ini");
        std::fs::create_dir_all(folder.join("Maps")).expect("a maps folder");
        std::fs::write(folder.join("Maps/Tracks.ini"), "[Map40]\nTrackName = Maps\\track-4\n").expect("a stage list");
        let lists = lists(&folder).expect("the stage list reads");
        assert_eq!(lists.first_stage.as_deref(), Some("Maps\\track-4"));
        assert_eq!(lists.first_stage_name, None);
        assert_eq!(lists.stage_display().as_deref(), Some("track-4"));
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
        let ready = Report { missing: Vec::new(), ngp: true, ngp_why: "7.4.778's DLL and its physics.rbz".to_owned() };
        let lists = Lists {
            cars: 118,
            stages: 42,
            first_car: None,
            first_stage: None,
            first_stage_name: None,
            stage_ids: Vec::new(),
            stage_names: Vec::new(),
        };
        assert_eq!(
            summary(&ready, Some(&lists)),
            "ok\nall there, NGP physics: there (7.4.778's DLL and its physics.rbz); 118 cars, 42 stages\n"
        );

        let empty = Report { missing: vec!["misc.rbz".to_owned()], ngp: false, ngp_why: String::new() };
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
