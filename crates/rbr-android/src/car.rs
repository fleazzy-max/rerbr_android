//! The car the player drives, read from the install the way the desktop's `rbr_render::car::load` reads it.
//!
//! The stage side of the app reads `.lbs` itself and keeps positions, uvs and a material per triangle
//! ([`crate::stage::Drawable`]); the car side reuses the desktop's own loader, which assembles the model's parts,
//! wheels and placements into stage-space meshes, and keeps only the same four things here. That keeps one reader of
//! the car format in the workspace instead of two.
//!
//! Positions arrive in stage space with y up, already placed at the start pose, so the renderer draws the car with the
//! stage's own matrix.

use crate::stage::Drawable;

/// A car read and kept: what it is, and the triangles to draw.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    /// The `Cars.ini` name that was loaded (`XSARA`), matched ignoring case.
    pub name: String,
    pub geometry: Drawable,
    /// Meshes the loader produced, for the log: a car is many parts, not one.
    pub meshes: usize,
}

/// Reads car `name` from `install`, placed at `start` (position, yaw in radians) when the stage names one.
///
/// `rbr_render::car::load` takes a [`rbr_render::stage::Pose`]; a stage's start chunk gives a position and a rotation,
/// and the forward direction is that rotation's yaw applied to `-z`, the axis the model faces.
pub fn probe(install: &std::path::Path, name: &str, start: Option<([f32; 3], f32)>) -> Result<Loaded, String> {
    let data = rbr_formats::data::Data::new(install, None);
    let placement = rbr_render::car::placement_at(start.map(|(position, yaw)| rbr_render::stage::Pose {
        position: glam::Vec3::from(position),
        forward: glam::Vec3::new(-yaw.sin(), 0.0, -yaw.cos()),
    }));
    let car = rbr_render::car::load(&data, name, placement, rbr_render::car::Set::Exterior, false)
        .map_err(|e| format!("car {name}: {e}"))?;
    let geometry = drawable(&car.meshes);
    Ok(Loaded { name: car.name, geometry, meshes: car.meshes.len() })
}

/// The car's meshes as one drawable: positions, first uvs, triangles, and a material per triangle.
///
/// The material is the texture the draw names first, by its key's hash, which is all the renderer needs to tint a
/// surface apart from its neighbour until the car's pictures are read (`stage::drawable` does the same for the stage).
pub fn drawable(meshes: &[rbr_render::stage::Mesh]) -> Drawable {
    let mut out = Drawable::default();
    for mesh in meshes {
        let base = out.positions.len() as u32;
        out.positions.extend(mesh.vertices.iter().map(|vertex| vertex.position));
        out.uvs.extend(mesh.vertices.iter().map(|vertex| vertex.uv0));
        let first = out.indices.len();
        out.indices.extend(mesh.indices.iter().map(|index| base + index));
        // A draw covers a run of the mesh's indices; the triangles it covers take its texture as their material.
        out.materials.resize(out.indices.len() / 3, u32::MAX);
        for draw in &mesh.draws {
            let material = draw.state.textures[0].as_ref().map_or(u32::MAX, material_of);
            let start = first + draw.indices.start / 3;
            let end = (first + draw.indices.end / 3).min(out.materials.len());
            out.materials[start.min(end)..end].fill(material);
        }
    }
    out
}

/// A stable number for a texture reference: the same reference always tints the same way, across runs and phones.
fn material_of(texture: &rbr_render::stage::TextureRef) -> u32 {
    // The set is a fieldless enum, so its discriminant and the index together name the texture.
    (u32::from(texture.set as u16) << 24) | (texture.index & 0x00ff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texture_reference_names_one_material() {
        let stage = rbr_render::stage::TextureRef { set: rbr_render::stage::TextureSet::Stage, index: 7 };
        let car = rbr_render::stage::TextureRef { set: rbr_render::stage::TextureSet::Car, index: 7 };
        assert_eq!(material_of(&stage), material_of(&stage), "the same reference tints the same way");
        assert_ne!(material_of(&stage), material_of(&car), "a car's texture 7 is not the stage's texture 7");
    }

    #[test]
    fn an_empty_car_is_an_empty_drawable() {
        let drawable = drawable(&[]);
        assert!(drawable.positions.is_empty() && drawable.indices.is_empty());
        assert_eq!(drawable.triangles(), 0);
    }
}
