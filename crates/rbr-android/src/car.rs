//! The car the player drives, read from the install's own files.
//!
//! The stage side of the app reads `.lbs` itself and keeps positions, uvs and a material per triangle
//! ([`crate::stage::Drawable`]); the car side reads the model's `.sgc` the same way, with the format crate the app
//! already depends on, and keeps the same four things. The car's parts sit under their parents' matrices
//! (`sgc::chained_worlds`), so the vertices come out in the car's model space, which is where the renderer's model
//! matrix puts them.
//!
//! The car's pictures are the ones its material sections name: `<car>.ini` gives each face its material, and
//! `<car>_shaders.ini` names that material's diffuse bitmap (`car_parts`), which is read, decoded and downscaled the way
//! the stage's pictures are.
//!
//! The desktop's `rbr_render::car::load` does more (specular, damage, lamps, dirt); none of it is needed to show a car
//! standing on a stage, and depending on the renderer would drag its sound and window stack into the APK.

use crate::stage::Drawable;
use rbr_formats::cars::CarEntry;
use rbr_formats::{car_parts, ini, sgc};
use std::collections::HashMap;
use std::path::Path;

/// The largest side a car's picture is uploaded at, in texels. The A04e holds 4096, but a livery at that side is 20 MiB
/// and the stage's pictures are in memory too. At 1024 a fourteen-material car was 41 MiB and its upload stalled the
/// frame for seven seconds; at 512 the same car is about a quarter of that, and the car is metres from the camera.
pub const PICTURE_SIDE: u32 = 512;

/// A car read and kept: what it is, and the triangles to draw.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    /// The `Cars.ini` file name that was loaded (`impreza.sgc`).
    pub name: String,
    /// The `NN` of its `[CarNN]`, which the game's physics names the car by.
    pub index: usize,
    pub geometry: Drawable,
    /// Meshes the model holds, for the log: a car is many parts, not one.
    pub meshes: usize,
    /// The car's pictures, by the material number its triangles carry.
    pub pictures: HashMap<u32, crate::textures::Texture>,
    /// What the picture reading left out, one line each, for the log.
    pub picture_notes: Vec<String>,
    /// The meshes and faces the car does not draw, one line each, for the log: the ghost set, the null material and
    /// the loader's dropped parts, with their triangles.
    pub skipped: Vec<String>,
    /// Every material the model's triangles carry, one line each: its face name, its triangles, and the picture it got
    /// or why it has none. The car's panels that came out untextured on the phone are named here.
    pub materials: Vec<String>,
    /// How far the model's origin stands above the ground it rests on: the depth of its lowest point below its origin,
    /// which is the bottom of the tyres. The model's origin is not at ground level.
    pub lift: f32,
}

/// Reads car `name` (its `.sgc` file's name, matched ignoring case) from `install`.
///
/// The vertices stay in the car's model space: the scene's model matrix places the car on the stage, and moves it when
/// it drives.
pub fn probe(install: &std::path::Path, name: &str) -> Result<Loaded, String> {
    let entry = entry(install, name)?;
    let path = rbr_formats::cars::resolve(install, &entry.file_name)
        .ok_or_else(|| format!("{}: not under {}", entry.file_name, install.display()))?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let elements = sgc::parse(&bytes).map_err(|e| format!("sgc::parse on {}: {e}", path.display()))?;
    let (geometry, skipped) = drawable(&elements);
    let meshes = elements.iter().filter(|element| matches!(element, sgc::Element::Mesh(_))).count();
    let (pictures, picture_notes, materials) = pictures(install, &entry, &elements);
    let lift = lift(&geometry);
    Ok(Loaded {
        name: name.to_owned(),
        index: entry.index,
        geometry,
        meshes,
        pictures,
        picture_notes,
        materials,
        skipped,
        lift,
    })
}

/// The `Cars.ini` entry of car `name`, matched on its file name ignoring case.
fn entry(install: &Path, name: &str) -> Result<CarEntry, String> {
    let ini = rbr_formats::cars::resolve(install, "Cars\\Cars.ini")
        .ok_or_else(|| format!("Cars\\Cars.ini: not under {}", install.display()))?;
    let text = std::fs::read_to_string(&ini).map_err(|e| format!("{}: {e}", ini.display()))?;
    let entries = rbr_formats::cars::parse(&text).map_err(|e| format!("{}: {e}", ini.display()))?;
    entries
        .into_iter()
        .find(|entry| names(&entry.file_name, name))
        .ok_or_else(|| format!("{name}: no Cars.ini entry names it"))
}

/// The car's pictures, by the material number its triangles carry, and a line for each one that was not read.
///
/// The car's `.ini` gives each face its material class (`FaceBlock<N>_Material` of the part section named after the
/// mesh), and `<car>_shaders.ini` names that material's diffuse bitmap through its texture set. A face whose material
/// names no picture, or whose picture cannot be read, keeps the material's tint.
fn pictures(
    install: &Path,
    entry: &CarEntry,
    elements: &[sgc::Element],
) -> (HashMap<u32, crate::textures::Texture>, Vec<String>, Vec<String>) {
    let parts = read_ini(install, &entry.ini_file);
    let shaders = read_ini(install, &entry.shader_file);
    let mut pictures = HashMap::new();
    let mut notes = Vec::new();
    let mut materials = Vec::new();
    for material in picture_paths(elements, &parts, &shaders) {
        let line = match &material.picture {
            Ok(dos_path) => match picture(install, dos_path) {
                Some(texture) => {
                    pictures.insert(material.key, texture);
                    format!("{} ({} triangles) <- {dos_path}", material.face, material.triangles)
                }
                None => {
                    let line = format!("{} ({} triangles): {dos_path} not read", material.face, material.triangles);
                    notes.push(line.clone());
                    line
                }
            },
            Err(reason) => {
                let line = format!("{} ({} triangles): no picture, {reason}", material.face, material.triangles);
                notes.push(line.clone());
                line
            }
        };
        materials.push(line);
    }
    (pictures, notes, materials)
}

/// A material the model's triangles carry: its number, the face name the model stores, its triangles, and the picture
/// its `.ini` and shader files name, or why they name none.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Material {
    key: u32,
    face: String,
    triangles: u64,
    picture: Result<String, String>,
}

/// Every material the model's faces carry, once each, with the picture its `.ini` and shader files name.
///
/// A mesh's part is the `<car>.ini` section named after its node, and its faces' materials are that part's face blocks
/// in face order. A mesh with no part, or a material with no diffuse bitmap, is reported with the reason: those are the
/// panels that keep their tint on the screen, and the log has to name them.
fn picture_paths(elements: &[sgc::Element], parts: &[ini::Section], shaders: &[ini::Section]) -> Vec<Material> {
    let mut materials: Vec<Material> = Vec::new();
    let mut seen: HashMap<u32, usize> = HashMap::new();
    for element in elements {
        let sgc::Element::Mesh(mesh) = element else { continue };
        let part = car_parts::section(parts, &mesh.node.name);
        let blocks = part.map(car_parts::face_blocks).unwrap_or_default();
        for (index, face) in mesh.faces.iter().enumerate() {
            let key = hash(&face.name);
            let triangles = u64::from(face.prim_count);
            if let Some(&at) = seen.get(&key) {
                materials[at].triangles += triangles;
                continue;
            }
            let picture = match part {
                None => Err(format!("no car .ini section for the mesh {}", mesh.node.name)),
                Some(_) => {
                    let material = blocks.get(index).map_or(face.name.as_str(), |block| block.material.as_str());
                    car_parts::diffuse_path(shaders, material)
                        .map(str::to_owned)
                        .ok_or_else(|| format!("no diffuse bitmap for the material {material}"))
                }
            };
            seen.insert(key, materials.len());
            materials.push(Material { key, face: face.name.clone(), triangles, picture });
        }
    }
    materials
}

/// How far the model's origin stands above the ground: the lowest vertex is the bottom of a tyre, and the origin is
/// above it. Clamped, because a stray part far below the car must not lift it into the air.
fn lift(geometry: &Drawable) -> f32 {
    let lowest = geometry.positions.iter().map(|position| position[1]).fold(f32::MAX, f32::min);
    if !lowest.is_finite() {
        return 0.0;
    }
    (-lowest).clamp(0.0, 2.0)
}

/// The ini sections of a car file in the install, or none when it cannot be read: a car without them is drawn tinted.
fn read_ini(install: &Path, dos_path: &str) -> Vec<ini::Section> {
    rbr_formats::cars::resolve(install, dos_path)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| ini::parse(&text).ok())
        .unwrap_or_default()
}

/// A picture read, decoded, downscaled to [`PICTURE_SIDE`] and mipmapped, or `None` when it cannot be.
fn picture(install: &Path, dos_path: &str) -> Option<crate::textures::Texture> {
    let path = rbr_formats::cars::resolve(install, dos_path)?;
    let bytes = std::fs::read(path).ok()?;
    let (width, height, pixels) = crate::textures::decode(&bytes).ok()?;
    let (width, height, pixels) = crate::textures::downscale_to(width, height, pixels, PICTURE_SIDE);
    Some(crate::textures::Texture { width, height, levels: crate::textures::mips(width, height, pixels) })
}

/// Whether `Cars.ini`'s `file_name` is the car asked for: the whole DOS path when the name has one (the game's list
/// hands over `Cars\xsara\xsara.sgc`), else just the file part (`xsara.sgc`). Ignoring case, as the game's folders are.
fn names(file_name: &str, name: &str) -> bool {
    if name.contains(['\\', '/']) {
        file_name.eq_ignore_ascii_case(name)
    } else {
        file_name.rsplit(['\\', '/']).next().is_some_and(|file| file.eq_ignore_ascii_case(name))
    }
}

/// The model's meshes as one drawable: positions, first uvs, triangles, and a material per triangle.
///
/// Each mesh is placed the way the game places it: its chained world matrix (`sgc::chained_worlds`) and then its own
/// 56-byte transform block, which the loader composes into a second matrix (`part_to_car`, the desktop's
/// `coords::part_to_car`). On the body the block is the identity; on the wheels it turns the mesh by pi about y, and on
/// the doors it undoes the node's rotation. Without it the parts whose block is not the identity stand away from the
/// car — which is what the first run on the phone showed. A face's name is its material, so the model's panels are told
/// apart before its pictures are read.
pub fn drawable(elements: &[sgc::Element]) -> (Drawable, Vec<String>) {
    let chained = sgc::chained_worlds(elements);
    let parents = parents_of(elements);
    let mut out = Drawable::default();
    let mut skipped = Vec::new();
    for element in elements {
        let sgc::Element::Mesh(mesh) = element else { continue };
        if let Some((at, reason)) = skipped_part(&mesh.node, &parents) {
            let triangles: u32 = mesh.faces.iter().map(|face| face.prim_count).sum();
            skipped.push(format!("{} under {at}: {triangles} triangles, {reason}", mesh.node.name));
            continue;
        }
        let world = chained.get(&mesh.node.id).copied().unwrap_or(mesh.node.world);
        let placement = part_to_car(world, mesh.node.transform.words());
        let base = out.positions.len() as u32;
        for (index, vertex) in mesh.vertices.iter().enumerate() {
            out.positions.push(apply(&placement, vertex.position));
            out.uvs.push(mesh.uvs.get(index).copied().unwrap_or([0.0; 2]));
        }
        // Each triangle's material, by the face whose run covers it: `start_index` is an offset into the mesh's own
        // triangles (`start_index / 3` triangles in, as the desktop reads it) and the face's name is their material.
        let mut names: Vec<Option<&str>> = vec![None; mesh.triangles.len()];
        for face in &mesh.faces {
            let count = face.prim_count as usize;
            let start =
                (face.start_index as usize).checked_div(3).filter(|_| (face.start_index as usize).is_multiple_of(3));
            let Some(start) = start else { continue };
            let end = (start + count).min(names.len());
            if start < end {
                names[start..end].fill(Some(face.name.as_str()));
            }
        }
        // The ghost set and the null material are in the model but are not the car: drawn as they are, the ghost's
        // inflated shell covers the paint (the pink bonnet on the phone) and the null faces have no picture to name.
        let mut dropped: Vec<(&str, u32)> = Vec::new();
        for (triangle, triangle_indices) in mesh.triangles.iter().enumerate() {
            let name = names[triangle];
            if skip_material(name.unwrap_or_default()).is_some() {
                let name = name.unwrap_or_default();
                match dropped.iter_mut().find(|(dropped, _)| *dropped == name) {
                    Some((_, count)) => *count += 1,
                    None => dropped.push((name, 1)),
                }
                continue;
            }
            out.indices.extend(triangle_indices.iter().map(|index| base + u32::from(*index)));
            out.materials.push(name.map_or(u32::MAX, hash));
        }
        for (name, triangles) in dropped {
            skipped.push(format!("{name}: {triangles} triangles, {}", skip_material(name).unwrap_or("not drawn")));
        }
    }
    (out, skipped)
}

/// Every node of the model by its id: a mesh's node names its part, and its ancestors name the set it belongs to.
fn parents_of(elements: &[sgc::Element]) -> HashMap<i32, &sgc::Node> {
    let mut nodes = HashMap::new();
    for element in elements {
        match element {
            sgc::Element::Mesh(mesh) => nodes.insert(mesh.node.id, &mesh.node),
            sgc::Element::Node(node) => nodes.insert(node.id, node),
            _ => None,
        };
    }
    nodes
}

/// The first ancestor-or-self of `node` whose name puts it in a set the car is not drawn from, with its reason.
fn skipped_part<'a>(node: &'a sgc::Node, nodes: &HashMap<i32, &'a sgc::Node>) -> Option<(&'a str, &'static str)> {
    let mut current = Some(node);
    for _ in 0..64 {
        let at = current?;
        if let Some(reason) = skip_part(&at.name) {
            return Some((at.name.as_str(), reason));
        }
        current = nodes.get(&at.parent).copied();
    }
    None
}

/// Why a mesh is not part of the car, when it is not: the sets the desktop's `car/parts.rs` never draws with the body.
///
/// The ghost set is the replay ghost (`ghost_`), inflated so it never z-fights, and drawn over the paint it hid the
/// car's own panels on the phone. The overlays and planes (`texture_`, `Plane_`) are quads the game composes itself, and
/// the `k_`/`d_` parts are the ones the loader drops.
fn skip_part(node: &str) -> Option<&'static str> {
    const SKIPPED: [(&str, &str); 5] = [
        ("ghost_", "the ghost set, drawn only as the replay ghost"),
        ("texture_", "an overlay quad"),
        ("plane_", "a plane quad"),
        ("k_", "a part the loader drops"),
        ("d_", "a part the loader drops"),
    ];
    SKIPPED
        .iter()
        .find(|(prefix, _)| node.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix)))
        .map(|(_, reason)| *reason)
}

/// Why a face's material is not drawn, when it is not: the ghost's own material, the null material, and a face that
/// names nothing at all.
fn skip_material(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Some("a face with no material");
    }
    if name.len() >= 7 && name[..7].eq_ignore_ascii_case("ghost::") {
        return Some("the ghost set's material");
    }
    name.eq_ignore_ascii_case("null").then_some("the null material")
}

/// A 4x4 matrix in the column-vector convention: `m[row][column]`, the translation in the last column.
type Mat4 = [[f32; 4]; 4];

/// A mesh's placement in its car: `F * T * R1 * R2 * S * R2^-1`.
///
/// `F` is the node's chained world matrix (a 3x4 `[R | t]`), and the rest is its 14-word transform block read the way
/// HedgeHog3D reads it (`HH_H7ReadTransform`, 1.02 `0x1000c7a0`; `sgc::Transform::words` is the same order): a
/// translation, an angle and axis, a scale, and a second angle and axis, each rotation being the quaternion
/// `axis * sin(angle / 2), cos(angle / 2)`. This is the desktop's `coords::part_to_car`, word for word.
fn part_to_car(world: [[f32; 4]; 3], words: [f32; 14]) -> Mat4 {
    let translation = translation([words[0], words[1], words[2]]);
    let r1 = rotation(words[3], [words[4], words[5], words[6]]);
    let r2 = rotation(words[10], [words[11], words[12], words[13]]);
    let scale = scaling([words[7], words[8], words[9]]);
    let mut out = affine(world);
    for matrix in [translation, r1, r2, scale, transpose(r2)] {
        out = multiply(out, matrix);
    }
    out
}

/// `m * [p; 1]`, the translation column included.
fn apply(m: &Mat4, position: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|row| m[row][0] * position[0] + m[row][1] * position[1] + m[row][2] * position[2] + m[row][3])
}

/// `a * b`: `b` is applied first, as on column vectors.
fn multiply(a: Mat4, b: Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for (row, cells) in out.iter_mut().enumerate() {
        for (column, cell) in cells.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[row][k] * b[k][column]).sum();
        }
    }
    out
}

/// A 3x4 matrix whose rows are `[R | t]`, as a 4x4.
fn affine(world: [[f32; 4]; 3]) -> Mat4 {
    [world[0], world[1], world[2], [0.0, 0.0, 0.0, 1.0]]
}

fn translation(t: [f32; 3]) -> Mat4 {
    [[1.0, 0.0, 0.0, t[0]], [0.0, 1.0, 0.0, t[1]], [0.0, 0.0, 1.0, t[2]], [0.0, 0.0, 0.0, 1.0]]
}

fn scaling(s: [f32; 3]) -> Mat4 {
    [[s[0], 0.0, 0.0, 0.0], [0.0, s[1], 0.0, 0.0], [0.0, 0.0, s[2], 0.0], [0.0, 0.0, 0.0, 1.0]]
}

/// The rotation of the quaternion `axis * sin(angle / 2), cos(angle / 2)`.
fn rotation(angle: f32, axis: [f32; 3]) -> Mat4 {
    let (sin, cos) = (angle * 0.5).sin_cos();
    let (x, y, z, w) = (axis[0] * sin, axis[1] * sin, axis[2] * sin, cos);
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz) = (x * x2, x * y2, x * z2);
    let (yy, yz, zz) = (y * y2, y * z2, z * z2);
    let (wx, wy, wz) = (w * x2, w * y2, w * z2);
    [
        [1.0 - (yy + zz), xy - wz, xz + wy, 0.0],
        [xy + wz, 1.0 - (xx + zz), yz - wx, 0.0],
        [xz - wy, yz + wx, 1.0 - (xx + yy), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// The inverse of a rotation: its transpose, which is all a transform block's second rotation ever needs.
fn transpose(m: Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for (row, cells) in out.iter_mut().enumerate() {
        for (column, cell) in cells.iter_mut().enumerate() {
            *cell = m[column][row];
        }
    }
    out
}

/// A stable number for a material name: the same name always tints the same way, across runs and phones.
fn hash(name: &str) -> u32 {
    name.bytes().fold(2166136261, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(16777619))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An identity transform block: no translation, no rotation, unit scale.
    const IDENTITY_BLOCK: [f32; 14] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    #[test]
    fn a_world_matrix_places_a_vertex() {
        // A translation of (10, 2, -3) and no rotation: the row-major [R | t] form the format stores.
        let world = [[1.0, 0.0, 0.0, 10.0], [0.0, 1.0, 0.0, 2.0], [0.0, 0.0, 1.0, -3.0]];
        assert_eq!(apply(&affine(world), [1.0, 1.0, 1.0]), [11.0, 3.0, -2.0]);
        // A quarter turn about y: +z becomes +x, so (0, 0, 1) lands on (1, 0, 0).
        let turned = [[0.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0]];
        assert_eq!(apply(&affine(turned), [0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn an_identity_block_leaves_the_world_matrix_alone() {
        let world = [[1.0, 0.0, 0.0, 5.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let placed = part_to_car(world, IDENTITY_BLOCK);
        assert_eq!(apply(&placed, [1.0, 2.0, 3.0]), [6.0, 2.0, 3.0]);
    }

    #[test]
    fn a_blocks_translation_moves_the_mesh() {
        let mut block = IDENTITY_BLOCK;
        block[0..3].copy_from_slice(&[1.0, 2.0, 3.0]);
        let world = [[1.0, 0.0, 0.0, 10.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        assert_eq!(apply(&part_to_car(world, block), [0.0, 0.0, 0.0]), [11.0, 2.0, 3.0]);
    }

    #[test]
    fn a_blocks_half_turn_about_y_turns_the_mesh() {
        // The wheels' block turns them by pi about y, so a point on +x lands on -x.
        let mut block = IDENTITY_BLOCK;
        block[3] = std::f32::consts::PI;
        block[4..7].copy_from_slice(&[0.0, 1.0, 0.0]);
        let placed = part_to_car([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]], block);
        let turned = apply(&placed, [1.0, 0.0, 0.0]);
        assert!(turned[0] < -0.99 && turned[2].abs() < 0.01, "a half turn about y sends +x to -x: {turned:?}");
    }

    #[test]
    fn a_blocks_scale_applies() {
        let mut block = IDENTITY_BLOCK;
        block[7..10].copy_from_slice(&[2.0, 2.0, 2.0]);
        let placed = part_to_car([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]], block);
        assert_eq!(apply(&placed, [1.0, 0.0, 0.0]), [2.0, 0.0, 0.0]);
    }

    #[test]
    fn a_car_is_read_from_an_install_by_the_path_its_cars_ini_gives() {
        let root = std::env::temp_dir().join(format!("rbr-car-probe-{}", std::process::id()));
        let car_dir = root.join("Cars").join("XSARA");
        std::fs::create_dir_all(&car_dir).unwrap();
        std::fs::write(
            root.join("Cars").join("Cars.ini"),
            "[Car00]\r\nFileName \t= \"Cars\\xsara\\xsara.sgc\"\r\nIniFile \t= \"Cars\\xsara\\xsara.ini\"\r\n\
             ShaderFile\t= \"Cars\\xsara\\xsara_shaders.ini\"\r\nShaderSettings \t= \"Cars\\xsara\\xsara_shader_settings\"\r\n\
             TexturePath\t= \"Cars\\xsara\\Textures\\\"\r\n",
        )
        .unwrap();
        std::fs::write(
            car_dir.join("Xsara.sgc"),
            file(&[
                (sgc::KIND_HELPER, SUBTYPE_HELPER, node_body("car", 1, -1, [0.0; 3])),
                (sgc::KIND_GEOMETRY, 1, mesh_body(10, 1, [1.0, 0.0, 0.0], "external::carpaint")),
            ]),
        )
        .unwrap();
        // The whole path, as `game::lists` hands it over, and the bare file name as well.
        for name in ["Cars\\xsara\\xsara.sgc", "xsara.sgc"] {
            let loaded = probe(&root, name).expect("the car reads");
            assert_eq!(loaded.meshes, 1, "{name}");
            assert_eq!(loaded.geometry.triangles(), 1, "{name}");
            assert_eq!(loaded.geometry.positions[0], [1.0, 0.0, 0.0], "{name}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_car_is_named_by_its_path_or_its_file() {
        let listed = "Cars\\XSARA\\Xsara.sgc";
        assert!(names(listed, "Cars\\xsara\\xsara.sgc"), "the game's list gives the whole path");
        assert!(names(listed, "xsara.sgc"), "a bare file name matches the file part");
        assert!(!names(listed, "impreza.sgc"), "another car does not");
        assert!(!names(listed, "Cars\\impreza\\xsara.sgc"), "another folder with the same file does not");
    }

    #[test]
    fn a_material_name_hashes_to_one_number() {
        assert_eq!(hash("Body_1"), hash("Body_1"), "the same name tints the same way");
        assert_ne!(hash("Body_1"), hash("Body_2"), "two names tint apart");
    }

    /// A helper node's subtype, the one the format parses as a node (13; the constant itself is private).
    const SUBTYPE_HELPER: u32 = 13;

    /// The `.sgc` record framing: the banner, then `(12, kind, subtype, 1, length)` and the body.
    fn file(records: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
        let mut out = sgc::BANNER.to_vec();
        for (kind, subtype, body) in records {
            for word in [12u32, *kind, *subtype, 1, body.len() as u32] {
                out.extend_from_slice(&word.to_le_bytes());
            }
            out.extend_from_slice(body);
        }
        out
    }

    fn f32s(values: &[f32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// A node's body: name, ids, the transform block and a world matrix that only translates.
    fn node_body(name: &str, id: i32, parent: i32, translation: [f32; 3]) -> Vec<u8> {
        let mut b = name.as_bytes().to_vec();
        b.push(0);
        b.extend_from_slice(&id.to_le_bytes());
        b.extend_from_slice(&parent.to_le_bytes());
        // The identity block: no translation, no rotation, no scale. The field order is `words`': translation, angle
        // and axis, scale, second angle and axis.
        b.extend(f32s(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0]));
        b.extend(f32s(&[1.0, 0.0, 0.0, translation[0], 0.0, 1.0, 0.0, translation[1], 0.0, 0.0, 1.0, translation[2]]));
        b
    }

    /// A mesh body: three vertices on the x axis, one triangle and one face, named `face`.
    fn mesh_body(id: i32, parent: i32, translation: [f32; 3], face: &str) -> Vec<u8> {
        let mut b = node_body("e_test", id, parent, translation);
        b.extend(f32s(&[-1.0, -1.0, -1.0, 1.0, 1.0, 1.0]));
        b.extend_from_slice(&3i32.to_le_bytes());
        b.extend_from_slice(&0x17u32.to_le_bytes());
        for i in 0..3 {
            b.extend(f32s(&[i as f32, 0.0, 0.0, 0.0, 0.0, 1.0]));
        }
        for i in 0..3 {
            b.extend(f32s(&[i as f32, 0.5]));
        }
        b.extend_from_slice(&[255; 12]);
        b.extend_from_slice(&1i32.to_le_bytes());
        for index in [0u16, 1, 2] {
            b.extend_from_slice(&index.to_le_bytes());
        }
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(face.as_bytes());
        b.push(0);
        for word in [1i32, 0, 3, 0] {
            b.extend_from_slice(&word.to_le_bytes());
        }
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&1i32.to_le_bytes());
        b.extend_from_slice(&2u32.to_le_bytes());
        b.extend(f32s(&[0.5]));
        b
    }

    #[test]
    fn a_model_reads_as_positions_under_its_parents_matrices() {
        // The car's root (whose own matrix is the origin and contributes nothing), a part under it, and the mesh
        // under the part: the mesh's vertices land under both of its ancestors' matrices.
        let bytes = file(&[
            (rbr_formats::sgc::KIND_HELPER, SUBTYPE_HELPER, node_body("car", 1, -1, [7.0, 8.0, 9.0])),
            (rbr_formats::sgc::KIND_HELPER, SUBTYPE_HELPER, node_body("wheel_lf", 2, 1, [3.0, 0.0, 0.0])),
            (rbr_formats::sgc::KIND_GEOMETRY, 1, mesh_body(10, 2, [1.0, 0.0, 0.0], "external::carpaint")),
        ]);
        let elements = sgc::parse(&bytes).expect("a synthetic model parses");
        let (drawable, skipped) = drawable(&elements);
        assert!(skipped.is_empty(), "the body is drawn: {skipped:?}");
        assert_eq!(drawable.positions.len(), 3, "the mesh's three vertices");
        // (3, 0, 0) from the part and (1, 0, 0) from the mesh: the root's (7, 8, 9) is the car's origin, not an offset.
        assert_eq!(drawable.positions[0], [4.0, 0.0, 0.0]);
        assert_eq!(drawable.positions[2], [6.0, 0.0, 0.0]);
        assert_eq!(drawable.uvs[1], [1.0, 0.5], "the first uv comes through");
        assert_eq!(drawable.triangles(), 1);
        assert_eq!(drawable.materials, vec![hash("external::carpaint")], "one material for the one face");
    }

    #[test]
    fn a_face_finds_its_material_and_the_material_its_picture() {
        // The car's own `.ini` names each face's material class, and the shaders file names that material's bitmap
        // through the texture set. The material number here is the face's, the one its triangles carry.
        let bytes = file(&[
            (sgc::KIND_HELPER, SUBTYPE_HELPER, node_body("e_body", 1, -1, [0.0; 3])),
            (sgc::KIND_GEOMETRY, 1, mesh_body(10, 1, [0.0; 3], "external::carpaint")),
        ]);
        let elements = sgc::parse(&bytes).expect("a synthetic model parses");
        let parts = ini::parse(
            // The fixture's mesh record is named `e_test`, and a part section is named after its mesh.
            "[e_test]\nFaceBlock0_Shader = CarPaint\nFaceBlock0_Material = external::carpaint\n",
        )
        .expect("a part section");
        let shaders = ini::parse(
            "[TextureSets]\nTextureSet0 = TSX\n\n[TSX]\nbody.dds = cars\\xsara\\textures\\body.dds\n\n\
             [external::carpaint_diffuse_bitmap]\nFilename = body.dds\n",
        )
        .expect("a shaders file");
        let materials = picture_paths(&elements, &parts, &shaders);
        assert_eq!(materials.len(), 1, "one material, reported once");
        assert_eq!(materials[0].key, hash("external::carpaint"));
        assert_eq!(materials[0].face, "external::carpaint");
        assert_eq!(materials[0].triangles, 1);
        assert_eq!(
            materials[0].picture.as_deref(),
            Ok("cars\\xsara\\textures\\body.dds"),
            "the face's material names its diffuse bitmap"
        );
        // A model whose mesh has no part section keeps its tint rather than a wrong picture, and the report says why:
        // these are the panels that came out untextured on the phone, and a silent skip names none of them.
        let unparted = picture_paths(&elements, &[], &shaders);
        assert_eq!(unparted.len(), 1, "reported, not dropped");
        let reason = unparted[0].picture.as_deref().expect_err("no part section, so no picture");
        assert!(reason.contains("no car .ini section for the mesh"), "{reason}");
    }

    #[test]
    fn every_mesh_keeps_its_own_face_as_its_material() {
        // Two meshes, a face each: the second mesh's material must land on the second mesh's triangle. The combined
        // material list counts triangles while the index list counts vertices, and reading one as the other left every
        // mesh after the first without a material — a car in one flat colour.
        let bytes = file(&[
            (sgc::KIND_HELPER, SUBTYPE_HELPER, node_body("car", 1, -1, [0.0; 3])),
            (sgc::KIND_GEOMETRY, 1, mesh_body(10, 1, [0.0; 3], "external::carpaint")),
            (sgc::KIND_GEOMETRY, 1, mesh_body(11, 1, [1.0, 0.0, 0.0], "external::glass")),
        ]);
        let (drawable, skipped) = drawable(&sgc::parse(&bytes).expect("a synthetic model parses"));
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(drawable.triangles(), 2);
        assert_eq!(drawable.materials, vec![hash("external::carpaint"), hash("external::glass")]);
        assert!(!drawable.materials.contains(&u32::MAX), "no triangle is left without a material");
    }

    #[test]
    fn a_model_with_no_meshes_is_an_empty_drawable() {
        let (drawable, skipped) = drawable(&[]);
        assert!(skipped.is_empty());
        assert!(drawable.positions.is_empty() && drawable.indices.is_empty());
        assert_eq!(drawable.triangles(), 0);
    }

    /// The ghost set is in the model and is not the car: drawn with the body, its inflated shell covered the paint —
    /// the pink bonnet and the wrong roof on the phone. Its triangles are not drawn, and the log says which mesh it was.
    #[test]
    fn the_ghost_set_and_the_null_material_are_not_drawn() {
        let bytes = file(&[
            (sgc::KIND_HELPER, SUBTYPE_HELPER, node_body("car", 1, -1, [0.0; 3])),
            (sgc::KIND_GEOMETRY, 1, mesh_body(10, 1, [0.0; 3], "external::carpaint")),
            (sgc::KIND_GEOMETRY, 1, mesh_body(11, 1, [0.0; 3], "ghost:: ghost")),
            (sgc::KIND_GEOMETRY, 1, mesh_body(12, 1, [0.0; 3], "null")),
        ]);
        let (drawable, skipped) = drawable(&sgc::parse(&bytes).expect("a synthetic model parses"));
        assert_eq!(drawable.triangles(), 1, "only the paint is drawn");
        assert_eq!(drawable.materials, vec![hash("external::carpaint")]);
        let log = skipped.join(" | ");
        assert!(log.contains("ghost:: ghost: 1 triangles"), "{log}");
        assert!(log.contains("null: 1 triangles"), "{log}");
    }

    /// A mesh the desktop never draws with the body is dropped whole, by its node name, and named in the log.
    #[test]
    fn a_ghost_part_is_dropped_by_its_node_name() {
        let bytes = file(&[
            (sgc::KIND_HELPER, SUBTYPE_HELPER, node_body("car", 1, -1, [0.0; 3])),
            (sgc::KIND_HELPER, SUBTYPE_HELPER, node_body("ghost_body", 2, 1, [0.0; 3])),
            (sgc::KIND_GEOMETRY, 1, mesh_body(10, 2, [0.0; 3], "external::carpaint")),
        ]);
        let (drawable, skipped) = drawable(&sgc::parse(&bytes).expect("a synthetic model parses"));
        assert_eq!(drawable.triangles(), 0, "the ghost's mesh is not drawn");
        assert!(skipped.iter().any(|line| line.contains("under ghost_body: 1 triangles")), "{skipped:?}");
    }
}
