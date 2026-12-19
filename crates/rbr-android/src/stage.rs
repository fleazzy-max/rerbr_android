//! Loading a stage, one step at a time: read its geometry and count it, then (later) draw it. Nothing here draws.
//!
//! The geometry of a retail stage is its `.lbs` (`rbr_render::stage::load` reads that file), not the `.sgc` the cars
//! use — a stage asked for as `track-4.sgc` is a stage that is never found.

use std::path::Path;

/// What a stage's geometry turned out to be.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    /// Geometry blocks, the stage's meshes.
    pub meshes: usize,
    /// Draw chunks, which is what the renderer will draw one call each.
    pub chunks: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub bytes: usize,
}

impl Summary {
    /// The counts, short enough to sit on one line of a phone's status.
    pub fn counts(&self) -> String {
        format!("{} meshes, {} triangles", self.meshes, self.triangles)
    }
}

/// The name a reader opens, from the name `Tracks.ini` gives.
///
/// `Tracks.ini` spells a retail stage `Maps\track-4`, which is a path as the game writes it, not one this side can
/// open: the readers want `track-4` and find it in the install's `Maps`. A stage that really is named by a folder
/// (RallySimFans) keeps its path, because its files are beside it and not in `Maps`.
pub fn stage_id(_install: &Path, stage: &str) -> String {
    // Whatever the caller holds, the name that reaches a reader is clean: quoted, padded, or both, is not a file name.
    let stage = &crate::game::clean(stage);
    let as_path = Path::new(stage);
    if as_path.parent().is_some_and(|parent| !parent.as_os_str().is_empty() && parent.is_dir()) {
        return stage.to_owned();
    }
    rbr_formats::stage_files::name(stage).to_owned()
}

/// A folder's files by lowercased name, read once.
///
/// The game's files are named as Windows named them and Android is case-sensitive, so `Track-4.lbs` and
/// `track-4.lbs` are two different files here and one file on the install the player copied over. Every lookup goes
/// through this map, the way the desktop's own `stage_files::file_in` matches names ignoring case.
pub struct Index {
    files: std::collections::HashMap<String, std::path::PathBuf>,
}

impl Index {
    /// Lists `dir` once. A folder that cannot be read is an empty index, not an error: the reason a stage is missing
    /// is then said by the lookup that fails.
    pub fn of(dir: &Path) -> Index {
        let mut files = std::collections::HashMap::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().is_file() {
                    files.insert(entry.file_name().to_string_lossy().to_lowercase(), entry.path());
                }
            }
        }
        Index { files }
    }

    pub fn get(&self, file: &str) -> Option<&std::path::Path> {
        self.files.get(&file.to_lowercase()).map(std::path::PathBuf::as_path)
    }

    /// Every file whose name contains `needle`, ignoring case, sorted, for the log.
    pub fn containing(&self, needle: &str, limit: usize) -> Vec<String> {
        let needle = needle.to_lowercase();
        let mut names: Vec<String> = self
            .files
            .iter()
            .filter(|(key, _)| key.contains(&needle))
            .map(|(_, path)| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default())
            .collect();
        names.sort();
        names.truncate(limit);
        names
    }
}

/// Reads a stage's geometry the way the desktop does — `<name>.lbs`, matched ignoring case in the folder the name
/// points at — and counts it.
///
/// `rbr_render::stage::load` opens `stage_files::file_in(maps, name, "lbs")`, whose `in_dir` matches ignoring case;
/// asking `Data::resolve` for `Maps\track-4.lbs` instead is case-sensitive and found nothing on an install whose
/// files are `Track-4.lbs`.
pub fn probe(install: &Path, stage: &str) -> Result<Summary, String> {
    let maps = install.join("Maps");
    let id = stage_id(install, stage);
    let as_path = Path::new(&id);
    let (dir, file) = match as_path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        Some(parent) => (parent.to_path_buf(), rbr_formats::stage_files::name(&id).to_owned()),
        None => (maps.clone(), id.clone()),
    };
    let wanted = format!("{file}.lbs");
    let index = Index::of(&dir);
    let path = index
        .get(&wanted)
        .ok_or_else(|| format!("{wanted}: not in {} ({} files there)", dir.display(), index.files.len()))?;
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if rbr_formats::stage_files::encrypted(&bytes) {
        return Err(format!("{}: encrypted by RallySimFans (not readable)", path.display()));
    }
    let parsed = rbr_formats::lbs::parse(&bytes).map_err(|e| format!("lbs::parse on {}: {e}", path.display()))?;
    Ok(count(&parsed.chunks, bytes.len()))
}

/// Counts the geometry in a parsed `.lbs`. Apart from the file so it can be tested without one.
pub fn count(chunks: &[rbr_formats::lbs::Chunk<'_>], bytes: usize) -> Summary {
    let mut summary = Summary { bytes, ..Summary::default() };
    for chunk in chunks {
        if let rbr_formats::lbs::Chunk::Geometry(geometry) = chunk {
            for block in &geometry.blocks {
                summary.meshes += 1;
                for render in &block.chunks {
                    summary.chunks += 1;
                    summary.vertices += render.vertex_count as usize;
                    summary.triangles += render.prim_count as usize;
                }
            }
        }
    }
    summary
}

/// What is inside the install's `Maps`, for the log: folder names, and a few file names of each.
///
/// Names only. This is how a stage that the lists name but the readers cannot find is diagnosed from the phone,
/// without the owner copying files off it.
pub fn layout(install: &Path) -> Vec<String> {
    let maps = install.join("Maps");
    let Ok(entries) = std::fs::read_dir(&maps) else {
        return vec![format!("maps: {} is not readable", maps.display())];
    };
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            folders.push(name);
        } else {
            files.push(name);
        }
    }
    folders.sort();
    files.sort();
    let mut lines = vec![format!("maps: {} folders, {} files in {}", folders.len(), files.len(), maps.display())];
    lines.push(format!("maps folders: {}", take(&folders, 8).join(", ")));
    lines.push(format!("maps files: {}", take(&files, 8).join(", ")));
    // The names that look like stages, up to sixty: what the install actually calls them, which is the one fact a
    // naming fault needs and the log can carry.
    let index = Index::of(&maps);
    lines.push(format!("maps track*: {}", index.containing("track", 60).join(", ")));
    for folder in take(&folders, 3) {
        let mut inner = Vec::new();
        if let Ok(entries) = std::fs::read_dir(maps.join(&folder)) {
            for entry in entries.flatten() {
                inner.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        inner.sort();
        lines.push(format!("maps/{folder}: {}", take(&inner, 6).join(", ")));
    }
    lines
}

fn take(names: &[String], count: usize) -> Vec<String> {
    names.iter().take(count).cloned().collect()
}

/// Tries the stages the list names, in order, until one reads. Returns the winner and one line per stage tried.
///
/// A stage that cannot be read is not a reason to stop: an install has 68 of them, and the first one the lists name
/// is not always one whose files are there.
pub fn try_stages(install: &Path, ids: &[String], limit: usize) -> (Option<(String, Summary)>, Vec<String>) {
    let mut reports = Vec::new();
    for id in ids.iter().take(limit) {
        match probe(install, id) {
            Ok(summary) => {
                reports.push(format!("{id}: {} bytes, {} meshes, {} triangles", summary.bytes, summary.meshes, summary.triangles));
                return (Some((id.clone(), summary)), reports);
            }
            Err(e) => reports.push(format!("{id}: {e}")),
        }
    }
    (None, reports)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rbr-android-stage-{name}"));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a temp folder");
        path
    }

    #[test]
    fn a_retail_stage_name_becomes_the_file_it_opens() {
        let install = temp("retail");
        assert_eq!(stage_id(&install, "Maps\\track-4"), "track-4");
        assert_eq!(stage_id(&install, "\"Maps\\track-4\""), "track-4");
        assert_eq!(stage_id(&install, "Maps\\track-101_O"), "track-101_O");
    }

    #[test]
    fn a_stage_named_by_its_folder_keeps_the_folder() {
        let install = temp("rsf");
        let folder = install.join("rsf/Maps/101-Autiovaara II");
        std::fs::create_dir_all(&folder).expect("a stage folder");
        let stage = folder.join("track-101_O").to_string_lossy().into_owned();
        assert_eq!(stage_id(&install, &stage), stage);
    }

    #[test]
    fn an_empty_stage_counts_as_nothing() {
        assert_eq!(count(&[], 12), Summary { meshes: 0, chunks: 0, vertices: 0, triangles: 0, bytes: 12 });
    }

    #[test]
    fn the_counts_read_as_one_short_line() {
        let summary = Summary { meshes: 37, chunks: 90, vertices: 12_345, triangles: 6_789, bytes: 900_000 };
        assert_eq!(summary.counts(), "37 meshes, 6789 triangles");
    }

    #[test]
    fn the_layout_lists_folders_and_files_by_name() {
        let install = temp("layout");
        let maps = install.join("Maps");
        std::fs::create_dir_all(maps.join("101-Autiovaara II")).expect("a stage folder");
        std::fs::write(maps.join("track-4.lbs"), b"not a real stage").expect("a file");
        let lines = layout(&install).join("\n");
        assert!(lines.contains("101-Autiovaara II"), "{lines}");
        assert!(lines.contains("track-4.lbs"), "{lines}");
        assert!(lines.starts_with("maps: 1 folders, 1 files"), "{lines}");
    }

    #[test]
    fn a_lookup_ignores_case_the_way_the_install_does() {
        // The A04e's install is capitalised as Windows named it: `Clouds.lbs`, and its stages likewise.
        let install = temp("case");
        let maps = install.join("Maps");
        std::fs::create_dir_all(&maps).expect("a maps folder");
        std::fs::write(maps.join("Track-4.LBS"), b"geometry").expect("a stage file");
        let index = Index::of(&maps);
        assert!(index.get("track-4.lbs").is_some(), "lower case query, upper case file");
        assert!(index.get("TRACK-4.LBS").is_some(), "upper case query");
        assert!(index.get("track-5.lbs").is_none(), "a file that is not there");
        assert_eq!(index.containing("track", 60), vec!["Track-4.LBS".to_owned()]);
    }

    #[test]
    fn a_stage_file_that_is_there_is_read_even_with_another_case() {
        // `probe` finds `Track-4.LBS` for `Maps\track-4`, then says the file is not a stage — which is the proof the
        // lookup matched. "not found" here would be the old fault.
        let install = temp("case-probe");
        let maps = install.join("Maps");
        std::fs::create_dir_all(&maps).expect("a maps folder");
        std::fs::write(maps.join("Track-4.LBS"), b"not really a stage").expect("a stage file");
        let error = probe(&install, "Maps\\track-4").expect_err("garbage is not geometry");
        assert!(error.contains("lbs::parse"), "{error}");
        assert!(error.contains("Track-4.LBS"), "the error names the file it read: {error}");
    }

    #[test]
    fn a_stage_that_is_not_there_says_how_many_files_the_folder_holds() {
        let install = temp("case-missing");
        let maps = install.join("Maps");
        std::fs::create_dir_all(&maps).expect("a maps folder");
        std::fs::write(maps.join("Clouds.lbs"), b"x").expect("a file");
        let error = probe(&install, "Maps\\track-4").expect_err("no such stage");
        assert!(error.contains("not in"), "{error}");
        assert!(error.contains("1 files there"), "the folder was listed: {error}");
    }

    #[test]
    fn a_missing_maps_folder_is_a_line_not_a_panic() {
        let install = temp("no-maps");
        let lines = layout(&install);
        assert!(lines[0].contains("not readable"), "{lines:?}");
    }

    #[test]
    fn trying_stages_reports_every_one_and_stops_at_the_first_that_reads() {
        let install = temp("try");
        std::fs::create_dir_all(install.join("Maps")).expect("a maps folder");
        let ids = vec!["Maps\\track-1".to_owned(), "Maps\\track-2".to_owned()];
        let (winner, reports) = try_stages(&install, &ids, 8);
        assert!(winner.is_none(), "neither stage is there");
        assert_eq!(reports.len(), 2, "{reports:?}");
        assert!(reports.iter().all(|report| report.contains("lbs")), "{reports:?}");
    }
}
