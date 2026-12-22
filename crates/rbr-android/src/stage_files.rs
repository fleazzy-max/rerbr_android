//! What a stage's physics is made of, read without booting it: the `.col` collision image, the `.mat` material table
//! and the `.trk` collision meshes with their placements — the walls, buildings, trees and poles a car runs into.
//!
//! Lines only: nothing here drives anything, and a file that cannot be read is a line rather than an error, so the boot
//! behind it still runs. `driver` logs these before it boots, which is where a stage with no collision would be noticed
//! instead of felt.

use std::time::Instant;

use rbr_formats::data::Data;

/// What the stage's physics world is made of, read without booting it: the `.col` collision image, the `.mat` material
/// table and the `.trk` collision meshes with their placements — the trees, poles and walls that stop a car.
///
/// Log only: nothing here drives anything. A file that cannot be read is a line, not an error, so the boot still runs.
pub fn world(data: &Data, stage: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let rss = crate::perf::rss_mib();
    for (extension, what) in [("col", "collision image"), ("mat", "material table"), ("trk", "collision meshes")] {
        let started = Instant::now();
        match rbr_formats::stage_files::read(data, stage, extension) {
            Ok(bytes) => lines.push(format!(
                "{what}: {stage}.{extension}, {} KiB read in {} ms",
                bytes.len() / 1024,
                started.elapsed().as_millis()
            )),
            Err(e) => lines.push(format!("{what}: {stage}.{extension}: {e}")),
        }
    }
    if let Ok(bytes) = rbr_formats::stage_files::read(data, stage, "mat") {
        match rbr_formats::mat::parse(&bytes) {
            Ok(mat) => lines.push(format!("material table: {} entries", mat.entries.len())),
            Err(e) => lines.push(format!("material table: {e:?}")),
        }
    }
    if let Ok(bytes) = rbr_formats::stage_files::read(data, stage, "trk") {
        match rbr_formats::trk::parse(&bytes) {
            Ok(trk) => {
                let mut meshes = 0;
                let mut placements = 0;
                let mut static_meshes = 0;
                let mut drive_line = 0;
                for chunk in &trk.chunks {
                    match &chunk.payload {
                        rbr_formats::trk::ChunkPayload::CollisionMeshes(data) => {
                            meshes += data.meshes.len();
                            static_meshes += data.meshes.iter().filter(|mesh| mesh.is_static()).count();
                            placements += data.meshes.iter().map(|mesh| mesh.objects.len()).sum::<usize>();
                        }
                        rbr_formats::trk::ChunkPayload::DriveLine(data) => drive_line += data.records.len(),
                        rbr_formats::trk::ChunkPayload::Opaque => {}
                    }
                }
                lines.push(format!(
                    "collision meshes: {meshes} ({static_meshes} static), {placements} placements, {drive_line} \
                     drive-line points"
                ));
            }
            Err(e) => lines.push(format!("collision meshes: {e:?}")),
        }
    }
    lines.push(format!("RSS after reading the stage's world: {} MiB (was {rss} MiB)", crate::perf::rss_mib()));
    lines
}
