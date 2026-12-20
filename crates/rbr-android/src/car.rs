//! The car the player drives, read from the install's own files.
//!
//! The stage side of the app reads `.lbs` itself and keeps positions, uvs and a material per triangle
//! ([`crate::stage::Drawable`]); the car side reads the model's `.sgc` the same way, with the format crate the app
//! already depends on, and keeps the same four things. The car's parts sit under their parents' matrices
//! (`sgc::chained_worlds`), so the vertices come out in the car's model space, which is where the renderer's model
//! matrix puts them.
//!
//! The desktop's `rbr_render::car::load` does more (shaders, damage, lamps, textures); none of it is needed to show a
//! car standing on a stage, and depending on the renderer would drag its sound and window stack into the APK.

use crate::stage::Drawable;
use rbr_formats::sgc;

/// A car read and kept: what it is, and the triangles to draw.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    /// The `Cars.ini` file name that was loaded (`impreza.sgc`).
    pub name: String,
    pub geometry: Drawable,
    /// Meshes the model holds, for the log: a car is many parts, not one.
    pub meshes: usize,
}

/// Reads car `name` (its `.sgc` file's name, matched ignoring case) from `install`.
///
/// The vertices stay in the car's model space: the scene's model matrix places the car on the stage, and moves it when
/// it drives.
pub fn probe(install: &std::path::Path, name: &str) -> Result<Loaded, String> {
    let path = model_file(install, name)?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let elements = sgc::parse(&bytes).map_err(|e| format!("sgc::parse on {}: {e}", path.display()))?;
    let geometry = drawable(&elements);
    let meshes = elements.iter().filter(|element| matches!(element, sgc::Element::Mesh(_))).count();
    Ok(Loaded { name: name.to_owned(), geometry, meshes })
}

/// The `.sgc` of car `name`: the `Cars.ini` entry whose file name is `name`, resolved ignoring case.
fn model_file(install: &std::path::Path, name: &str) -> Result<std::path::PathBuf, String> {
    let ini = rbr_formats::cars::resolve(install, "Cars\\Cars.ini")
        .ok_or_else(|| format!("Cars\\Cars.ini: not under {}", install.display()))?;
    let text = std::fs::read_to_string(&ini).map_err(|e| format!("{}: {e}", ini.display()))?;
    let entries = rbr_formats::cars::parse(&text).map_err(|e| format!("{}: {e}", ini.display()))?;
    let entry = entries
        .iter()
        .find(|entry| entry.file_name.rsplit(['\\', '/']).next().is_some_and(|file| file.eq_ignore_ascii_case(name)))
        .ok_or_else(|| format!("{name}: no Cars.ini entry names it ({} cars there)", entries.len()))?;
    rbr_formats::cars::resolve(install, &entry.file_name)
        .ok_or_else(|| format!("{}: not under {}", entry.file_name, install.display()))
}

/// The model's meshes as one drawable: positions, first uvs, triangles, and a material per triangle.
///
/// Each mesh is placed by its chained world matrix (a 3x4 row-major `[R | t]`, applied as `R * p + t`). A face's
/// name is its material, so the model's panels are told apart before its pictures are read.
pub fn drawable(elements: &[sgc::Element]) -> Drawable {
    let chained = sgc::chained_worlds(elements);
    let mut out = Drawable::default();
    for element in elements {
        let sgc::Element::Mesh(mesh) = element else { continue };
        let world = chained.get(&mesh.node.id).copied().unwrap_or(mesh.node.world);
        let base = out.positions.len() as u32;
        for (index, vertex) in mesh.vertices.iter().enumerate() {
            out.positions.push(place(world, vertex.position));
            out.uvs.push(mesh.uvs.get(index).copied().unwrap_or([0.0; 2]));
        }
        let first = out.indices.len();
        for triangle in &mesh.triangles {
            out.indices.extend(triangle.iter().map(|index| base + u32::from(*index)));
        }
        // A face covers a run of the mesh's triangles, in file order; they take its name as their material.
        out.materials.resize(out.indices.len() / 3, u32::MAX);
        for face in &mesh.faces {
            let start = first + face.start_index as usize / 3;
            let end = (start + face.prim_count as usize).min(out.materials.len());
            out.materials[start.min(end)..end].fill(hash(&face.name));
        }
    }
    out
}

/// `world * [p; 1]` for a 3x4 matrix whose rows are `[R | t]`.
fn place(world: [[f32; 4]; 3], position: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|row| {
        let w = &world[row];
        w[0] * position[0] + w[1] * position[1] + w[2] * position[2] + w[3]
    })
}

/// A stable number for a material name: the same name always tints the same way, across runs and phones.
fn hash(name: &str) -> u32 {
    name.bytes().fold(2166136261, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(16777619))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_matrix_places_a_vertex() {
        // A translation of (10, 2, -3) and no rotation: the row-major [R | t] form the format stores.
        let world = [[1.0, 0.0, 0.0, 10.0], [0.0, 1.0, 0.0, 2.0], [0.0, 0.0, 1.0, -3.0]];
        assert_eq!(place(world, [1.0, 1.0, 1.0]), [11.0, 3.0, -2.0]);
        // A quarter turn about y: +z becomes +x, so (0, 0, 1) lands on (1, 0, 0).
        let turned = [[0.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0]];
        assert_eq!(place(turned, [0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_material_name_hashes_to_one_number() {
        assert_eq!(hash("Body_1"), hash("Body_1"), "the same name tints the same way");
        assert_ne!(hash("Body_1"), hash("Body_2"), "two names tint apart");
    }

    #[test]
    fn a_model_with_no_meshes_is_an_empty_drawable() {
        let drawable = drawable(&[]);
        assert!(drawable.positions.is_empty() && drawable.indices.is_empty());
        assert_eq!(drawable.triangles(), 0);
    }
}
