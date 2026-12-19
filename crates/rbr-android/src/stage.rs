//! Step two of loading a stage: read its geometry and count it. Nothing is drawn yet — a count is something the owner
//! can confirm on the phone in one look, and geometry drawn wrongly is not.

use std::path::Path;

/// What a stage's geometry turned out to be.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub meshes: usize,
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
    // The folder the name points at has to exist *as written*: `Maps\track-4` names a file in the install's `Maps`,
    // and a reader given the whole string looks for a `Maps` folder beside itself instead.
    let as_path = Path::new(stage);
    if as_path.parent().is_some_and(|parent| !parent.as_os_str().is_empty() && parent.is_dir()) {
        return stage.to_owned();
    }
    rbr_formats::stage_files::name(stage).to_owned()
}

/// Reads a stage's geometry through the desktop's own reader and counts it.
pub fn probe(install: &Path, stage: &str) -> Result<Summary, String> {
    let data = rbr_formats::data::Data::new(install, None);
    let id = stage_id(install, stage);
    let bytes = rbr_formats::stage_files::read(&data, &id, "sgc")?;
    let elements = rbr_formats::sgc::parse(&bytes).map_err(|e| format!("sgc: {e}"))?;
    Ok(count(&elements, bytes.len()))
}

/// Counts the geometry in parsed elements. Apart from the file so it can be tested without one.
pub fn count(elements: &[rbr_formats::sgc::Element], bytes: usize) -> Summary {
    let mut summary = Summary { bytes, ..Summary::default() };
    for element in elements {
        if let rbr_formats::sgc::Element::Mesh(mesh) = element {
            summary.meshes += 1;
            summary.vertices += mesh.vertices.len();
            summary.triangles += mesh.triangles.len();
        }
    }
    summary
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
        // What the A04e's own `Tracks.ini` says, and the file it means.
        let install = temp("retail");
        assert_eq!(stage_id(&install, "Maps\\track-4"), "track-4");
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
        assert_eq!(count(&[], 12), Summary { meshes: 0, vertices: 0, triangles: 0, bytes: 12 });
    }

    #[test]
    fn the_counts_read_as_one_short_line() {
        let summary = Summary { meshes: 37, vertices: 12_345, triangles: 6_789, bytes: 900_000 };
        assert_eq!(summary.counts(), "37 meshes, 6789 triangles");
    }

    #[test]
    fn a_stage_that_is_not_there_is_a_sentence_not_a_panic() {
        let install = temp("missing");
        let error = probe(&install, "Maps\\track-4").expect_err("no stage file");
        assert!(error.contains("sgc"), "the error names the file it wanted: {error}");
    }
}
