//! Loading a stage, one step at a time: read its geometry, count it, and keep the triangles the scene draws.
//!
//! The geometry of a retail stage is its `.lbs` (`rbr_render::stage::load` reads that file), not the `.sgc` the cars
//! use — a stage asked for as `track-4.sgc` is a stage that is never found.
//!
//! [`drawable`] turns the parsed blocks into positions and triangles the same way the desktop's `block_mesh` does
//! (`crates/rbr-render/src/stage/mesh.rs`): position is the first float3 of every slot's vertex, indices are absolute
//! in their view's buffer, and a triangle whose index names a vertex the view does not have is dropped.

use std::path::Path;

/// What a stage's geometry turned out to be.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    /// The file the geometry came from, without its extension (`track-4_E`).
    pub file: String,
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

/// The most vertices and indices a stage may put on the GPU: at most 24 MB of vertices and 8 MB of indices, which
/// bounds a corrupt or hostile file and leaves every retail stage untouched (the A04e's track-4_E is about 12k
/// vertices).
pub const MAX_VERTICES: usize = 1_000_000;
pub const MAX_INDICES: usize = 2_000_000;

/// A stage's geometry, ready to upload: positions in stage metres and triangles as indices into them.
///
/// Positions are used as the file stores them. The `.lbs` is y-up in stage space (`notes/formats.md` "Stage
/// geometry"), which is the renderer's own convention, so no axis swap or scale is applied.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawable {
    /// Vertex positions, stage metres, y up.
    pub positions: Vec<[f32; 3]>,
    /// The first texture coordinate of each position, from its view's slot layout; `[0, 0]` when the slot has none.
    pub uvs: Vec<[f32; 2]>,
    /// Three indices a triangle, into `positions`.
    pub indices: Vec<u32>,
    /// The texture id each triangle's draw named first, one a triangle; `u32::MAX` when its draw named none. A tint
    /// derived from it separates the stage's surfaces, and nothing is read into the number beyond identity.
    pub materials: Vec<u32>,
    /// Triangles left out because an index named a vertex its view does not have, or a vertex that is not finite.
    pub dropped: usize,
    /// The caps cut the geometry short.
    pub truncated: bool,
    /// Vertices whose position is not finite, left out of the box so the camera stays on the stage.
    pub non_finite: usize,
    /// The box the finite positions span, when there are any.
    pub bounds: Option<Bounds>,
}

impl Drawable {
    /// How many different materials the stage's triangles use.
    pub fn distinct_materials(&self) -> usize {
        let mut ids: Vec<u32> = self.materials.clone();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    }

    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// An axis-aligned box: the lowest and highest corner of the positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Bounds {
    /// The middle of the box.
    pub fn centre(&self) -> [f32; 3] {
        [(self.min[0] + self.max[0]) * 0.5, (self.min[1] + self.max[1]) * 0.5, (self.min[2] + self.max[2]) * 0.5]
    }

    /// How far the box reaches on each axis.
    pub fn size(&self) -> [f32; 3] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1], self.max[2] - self.min[2]]
    }

    /// The radius of the sphere that holds the box: half its diagonal.
    pub fn radius(&self) -> f32 {
        let size = self.size();
        (size[0] * size[0] + size[1] * size[1] + size[2] * size[2]).sqrt() * 0.5
    }
}

/// Where the stage is looked at from, and the depth range that reaches all of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub near: f32,
    pub far: f32,
}

/// The nearest far plane a view is allowed to have: a draw distance of zero or a nonsense would clip everything.
fn limit(far_limit: f32) -> f32 {
    if far_limit.is_finite() {
        far_limit.max(NEAR * 10.0)
    } else {
        f32::INFINITY
    }
}

/// The scene pipeline's vertical field of view, in radians: `render::Scene` draws with 60 degrees.
const FOV_Y: f32 = std::f32::consts::PI / 3.0;

/// The framing multipliers a settings file may ask for. Closer than a quarter can put the eye inside the stage;
/// farther than four leaves it a speck on a phone.
pub const FRAMING_RANGE: std::ops::RangeInclusive<f32> = 0.25..=4.0;

/// The default framing multiplier: the stage's box fills the view.
pub const FRAMING: f32 = 1.0;

/// The stage view's eye height above the start pose, in metres: the driver's eye.
pub const EYE_HEIGHT: f32 = 1.2;
/// How far behind the start pose the eye sits at framing 1.0, in metres.
pub const BACK_OFF: f32 = 6.0;
/// How far ahead of the start pose the view looks at framing 1.0, in metres.
pub const AHEAD: f32 = 40.0;
/// The height above the start pose that the view looks at, in metres.
pub const TARGET_HEIGHT: f32 = 0.6;
/// The near plane of the start view: the eye is 1.2 m above the road, so nothing is wanted closer than this.
pub const NEAR: f32 = 0.3;

/// A stage read and kept: what it is, its triangles, and where the car starts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    pub summary: Summary,
    pub geometry: Drawable,
    /// The car start's position from the `(2,11)` chunk, for the log.
    pub start: Option<[f32; 3]>,
    /// The heading that chunk gives the car, unit length, or `None` when it gives none. Read the way the desktop's
    /// `start_pose` reads it: x is pitch and y is yaw, so the forward is `(sin yaw cos pitch, -sin pitch, cos yaw cos
    /// pitch)`; the matrix the chunk also carries is skipped, as the loader skips it.
    pub start_forward: Option<[f32; 3]>,
}

/// What each of the stage's materials is: its triangles, its share of the stage, the picture `[TextureInfo]` names
/// for it, and the average colour of that picture.
///
/// A white ground is either a picture that is white or a material with no picture at all, and the two need opposite
/// fixes: this line is what tells them apart. Sorted by triangles, so the ground is at the top.
pub fn material_report(
    materials: &[u32],
    pictures: &std::collections::HashMap<u32, crate::textures::Texture>,
    names: &std::collections::HashMap<u32, String>,
) -> Vec<String> {
    let mut counts: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for material in materials {
        *counts.entry(*material).or_default() += 1;
    }
    let mut order: Vec<(u32, usize)> = counts.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let total = materials.len().max(1);
    order
        .into_iter()
        .map(|(id, triangles)| {
            let share = 100.0 * triangles as f32 / total as f32;
            let name = match names.get(&id) {
                Some(name) => name.clone(),
                None if id == u32::MAX => "no texture on its draw".to_owned(),
                None => format!("no TextureInfo entry for {id}"),
            };
            match pictures.get(&id) {
                Some(picture) => {
                    let [r, g, b] = picture.average();
                    format!(
                        "{id}: {triangles} triangles ({share:.1}%), {name}, {}x{}, average colour {r:.2} {g:.2} {b:.2}",
                        picture.width, picture.height
                    )
                }
                None => format!("{id}: {triangles} triangles ({share:.1}%), {name}, NO PICTURE - it keeps its tint"),
            }
        })
        .collect()
}

impl Loaded {
    /// The diagnostic view: the eye on a diagonal above the stage's box, looking at its centre, far enough that the
    /// whole box fits the vertical field of view (the narrow one on the activity's locked landscape surface).
    ///
    /// `framing` multiplies that distance: 1 fills the view with the box, larger pulls back. It is clamped to
    /// [`FRAMING_RANGE`], and a value that is not a number is [`FRAMING`], so a settings file can never make a camera
    /// that sees nothing. The far plane is past the box with a margin; the near plane starts half way to the box's
    /// nearest point, so the depth buffer keeps its precision over a kilometre-long stage.
    /// The camera, with its far plane held to `far_limit`: the draw distance is what the quality level chose, and a
    /// stage that spans three kilometres must not quietly raise it back to four thousand metres.
    pub fn view(&self, framing: f32, far_limit: f32) -> Option<View> {
        let bounds = self.geometry.bounds?;
        let framing =
            if framing.is_finite() { framing.clamp(*FRAMING_RANGE.start(), *FRAMING_RANGE.end()) } else { FRAMING };
        let centre = bounds.centre();
        let radius = bounds.radius().max(1.0);
        // The stage's own start pose is where the game puts the car, so the view is taken from there and looks into the
        // stage: that shows the road the player will drive. Fitting the whole box instead put the eye two radii out —
        // 660 m on track-4 — and a corridor stage seen from that far is two thin ribbons against the sky, which is
        // exactly what the phone showed.
        if let Some(start) = self.start.filter(|start| start.iter().all(|value| value.is_finite())) {
            let (dx, dz) = (centre[0] - start[0], centre[2] - start[2]);
            let flat = (dx * dx + dz * dz).sqrt();
            // Towards the box's centre; a start in the middle has no direction of its own, so the game's +Z is used.
            let (fx, fz) = if flat > 1.0 { (dx / flat, dz / flat) } else { (0.0, 1.0) };
            let back = BACK_OFF * framing;
            let eye = [start[0] - fx * back, start[1] + EYE_HEIGHT, start[2] - fz * back];
            let ahead = AHEAD * framing.max(1.0);
            let target = [start[0] + fx * ahead, start[1] + TARGET_HEIGHT, start[2] + fz * ahead];
            // The farthest corner of the box still lies in front of the far plane, so no part of the stage is clipped.
            let far = (corner_distance(&bounds, eye) * 1.1 + 1.0).min(limit(far_limit));
            return Some(View { eye, target, near: NEAR, far });
        }
        // No start pose: fit the whole box, from a diagonal so the view is never straight down and the relief shows.
        // A sphere of `radius` seen from `distance` covers 2*asin(radius/distance); fit it in the field of view.
        let fit = radius / (FOV_Y * 0.5).sin();
        let distance = (fit * framing).max(radius * 1.05);
        // A diagonal, so the view is never straight down (the look-at would have no right vector) and the relief shows.
        let direction: [f32; 3] = [0.6, 0.35, 0.7];
        let length = (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2]).sqrt();
        let eye = [
            centre[0] + direction[0] / length * distance,
            centre[1] + direction[1] / length * distance,
            centre[2] + direction[2] / length * distance,
        ];
        Some(View {
            eye,
            target: centre,
            near: ((distance - radius) * 0.5).max(0.1),
            far: (distance + radius * 2.0 + 1.0).min(limit(far_limit)),
        })
    }
}

/// The distance from `eye` to the farthest corner of `bounds`.
fn corner_distance(bounds: &Bounds, eye: [f32; 3]) -> f32 {
    let mut far = 0.0f32;
    for x in [bounds.min[0], bounds.max[0]] {
        for y in [bounds.min[1], bounds.max[1]] {
            for z in [bounds.min[2], bounds.max[2]] {
                let offset = [x - eye[0], y - eye[1], z - eye[2]];
                far = far.max((offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt());
            }
        }
    }
    far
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

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The names as the install spells them, sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let mut names: Vec<&str> =
            self.files.values().filter_map(|path| path.file_name().and_then(|name| name.to_str())).collect();
        names.sort_unstable();
        names.into_iter()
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

/// The map number a `Tracks.ini` name gives: `Maps\track-4` and `track-4_O` both give 4.
///
/// `Tracks.ini` names a map and not a variant — `Maps\track-4` — while every file on disk is one variant,
/// `track-4_O.lbs`. The number is the whole of what the list says about the file.
pub fn map_number(stage: &str) -> Option<u32> {
    let cleaned = crate::game::clean(stage);
    let name = rbr_formats::stage_files::name(&cleaned);
    let rest = name.strip_prefix("track-").or_else(|| name.strip_prefix("Track-"))?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The variants of `number` that exist in `index`, sorted: `E`, `M`, `N`, `O`, `S` for the game's five.
///
/// The desktop's `Catalog::scan` collects `track-<n>_<L>.lbs` into a map's stages and sorts them by letter; the
/// launcher then loads `map.stages.first()`. So the choice is not `_O` and not a guess: it is the lowest letter the
/// install has.
pub fn variants(index: &Index, number: u32) -> Vec<char> {
    let prefix = format!("track-{number}_");
    let mut letters: Vec<char> = index
        .names()
        .filter_map(|name| {
            // The install's own spelling is capitalised as Windows wrote it, so the name is lowered before matching.
            let lower = name.to_ascii_lowercase();
            let stem = lower.strip_suffix(".lbs")?;
            let rest = stem.strip_prefix(&prefix)?;
            let mut letters = rest.chars();
            match (letters.next(), letters.next()) {
                (Some(letter), None) => Some(letter.to_ascii_uppercase()),
                _ => None,
            }
        })
        .collect();
    letters.sort_unstable();
    letters.dedup();
    letters
}

/// The variant the desktop would load: `track-<number>_<lowest letter>`.
pub fn resolve(index: &Index, stage: &str) -> Result<String, String> {
    let number = map_number(stage).ok_or_else(|| format!("{stage}: no track-<number> in the name"))?;
    let letters = variants(index, number);
    match letters.first() {
        Some(letter) => Ok(format!("track-{number}_{letter}")),
        None => Err(format!("track-{number}: no track-{number}_<letter>.lbs among {} files", index.len())),
    }
}

/// Reads a stage's geometry the way the desktop does — `<name>.lbs`, matched ignoring case in the folder the name
/// points at — and keeps its triangles.
///
/// `rbr_render::stage::load` opens `stage_files::file_in(maps, name, "lbs")`, whose `in_dir` matches ignoring case;
/// asking `Data::resolve` for `Maps\track-4.lbs` instead is case-sensitive and found nothing on an install whose
/// files are `Track-4.lbs`.
pub fn probe(install: &Path, stage: &str) -> Result<Loaded, String> {
    let maps = install.join("Maps");
    let id = stage_id(install, stage);
    let as_path = Path::new(&id);
    let (dir, file) = match as_path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        Some(parent) => (parent.to_path_buf(), rbr_formats::stage_files::name(&id).to_owned()),
        None => (maps.clone(), id.clone()),
    };
    let index = Index::of(&dir);
    // `Tracks.ini` names a map, the files are variants of it: the lowest letter that exists is the one the desktop's
    // launcher loads (`Catalog::scan` sorts a map's stages by letter, `preview` takes the first).
    let file = resolve(&index, &file)?;
    let wanted = format!("{file}.lbs");
    let path = index
        .get(&wanted)
        .ok_or_else(|| format!("{wanted}: not in {} ({} files there)", dir.display(), index.len()))?;
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if rbr_formats::stage_files::encrypted(&bytes) {
        return Err(format!("{}: encrypted by RallySimFans (not readable)", path.display()));
    }
    let parsed = rbr_formats::lbs::parse(&bytes).map_err(|e| format!("lbs::parse on {}: {e}", path.display()))?;
    let mut summary = count(&parsed.chunks, bytes.len());
    summary.file = file;
    let geometry = drawable(&parsed.chunks);
    let location = parsed.chunks.iter().find_map(|chunk| match chunk {
        rbr_formats::lbs::Chunk::StartLocation(location) => Some(location),
        _ => None,
    });
    let start = location.map(|location| location.position);
    let start_forward = location.and_then(|location| start_forward(location.rotation));
    Ok(Loaded { summary, geometry, start, start_forward })
}

/// The forward a start chunk's rotation gives: x is pitch, y is yaw, z is unused. `None` for a zero heading, which no
/// retail stage has but a hand-made one can.
pub fn start_forward(rotation: [f32; 3]) -> Option<[f32; 3]> {
    let [pitch, yaw, _] = rotation;
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    let forward = [sin_yaw * cos_pitch, -sin_pitch, cos_yaw * cos_pitch];
    let length = (forward[0] * forward[0] + forward[1] * forward[1] + forward[2] * forward[2]).sqrt();
    (length > 1e-6).then(|| [forward[0] / length, forward[1] / length, forward[2] / length])
}

/// Turns the parsed geometry into positions and triangles, the way the desktop's `block_mesh` does.
///
/// Every geometry block's views are concatenated, each view's base remembered. A render chunk draws triangles from
/// its view's index buffer, from `start_index`, `prim_count` triangles; each `u16` index is absolute in that view.
/// Triangles whose index names a vertex past the view's count are dropped, as the desktop drops them: some RSF stages
/// (141, 176, 177) index outside the range their chunk names.
/// Where a slot's first texture coordinate sits in its vertex, from `rbr-render`'s `slot_layout`: slot 0 has none, 5 and
/// 7 at 16, 6 and 8 at 28.
pub fn uv_offset(slot: usize) -> Option<usize> {
    match slot {
        0 => None,
        5 | 7 => Some(16),
        6 | 8 => Some(28),
        _ => None,
    }
}

/// The texture coordinate of vertex `vertex` in `view`, `[0, 0]` when the slot has none or the bytes do not lie inside
/// the buffer.
pub fn uv_at(view: &rbr_formats::lbs::Buffers<'_>, vertex: usize, slot: usize) -> [f32; 2] {
    let Some(offset) = uv_offset(slot) else { return [0.0; 2] };
    let Some(start) = vertex.checked_mul(view.stride).and_then(|start| start.checked_add(offset)) else {
        return [0.0; 2];
    };
    let Some(bytes) = view.vertices.get(start..start + 8) else { return [0.0; 2] };
    let value = |at: usize| f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let uv = [value(0), value(4)];
    if uv.iter().all(|value| value.is_finite()) {
        uv
    } else {
        [0.0; 2]
    }
}

pub fn drawable(chunks: &[rbr_formats::lbs::Chunk<'_>]) -> Drawable {
    drawable_within(chunks, MAX_VERTICES, MAX_INDICES)
}

/// [`drawable`] with the caps passed in, so a test can cut a small stage short.
fn drawable_within(chunks: &[rbr_formats::lbs::Chunk<'_>], max_vertices: usize, max_indices: usize) -> Drawable {
    let mut out = Drawable::default();
    for chunk in chunks {
        let rbr_formats::lbs::Chunk::Geometry(geometry) = chunk else { continue };
        for block in &geometry.blocks {
            let mut bases: [Option<usize>; 9] = [None; 9];
            for (slot, view) in block.views.iter().enumerate() {
                let Some(view) = view else { continue };
                // Position is the first float3 of every slot's vertex (`lbs::Buffers::position`); a stride that cannot
                // hold it is not a view this side can draw.
                if view.stride < 12 {
                    continue;
                }
                bases[slot] = Some(out.positions.len());
                for vertex in 0..view.vertex_count {
                    if out.positions.len() >= max_vertices {
                        out.truncated = true;
                        break;
                    }
                    let position = view.position(vertex).unwrap_or([0.0; 3]);
                    out.uvs.push(uv_at(view, vertex, slot));
                    if position.iter().all(|value| value.is_finite()) {
                        out.bounds = Some(grow(out.bounds, position));
                    } else {
                        // Submitted as the file holds it, but never allowed to stretch the camera's box.
                        out.non_finite += 1;
                    }
                    out.positions.push(position);
                }
                if out.positions.len() >= max_vertices {
                    out.truncated = true;
                    break;
                }
            }
            for draw in &block.chunks {
                let Some(view) = block.views.get(draw.view).copied().flatten() else { continue };
                let Some(base) = bases.get(draw.view).copied().flatten() else { continue };
                let material = draw.textures.first().copied().unwrap_or(u32::MAX);
                let start = draw.start_index as usize;
                let wanted = draw.prim_count as usize;
                // Only triangles whose indices exist are walked: a corrupt count cannot make the loop long.
                let available = view.index_count().saturating_sub(start) / 3;
                let triangles = wanted.min(available);
                for triangle in 0..triangles {
                    let at = start + 3 * triangle;
                    match [at, at + 1, at + 2].map(|i| view.index(i).map(usize::from)) {
                        [Some(a), Some(b), Some(c)] if [a, b, c].iter().all(|index| *index < view.vertex_count) => {
                            let [a, b, c] = [base + a, base + b, base + c];
                            if [a, b, c].iter().any(|index| *index >= out.positions.len()) {
                                out.truncated = true;
                            } else if [a, b, c].iter().all(|index| out.positions[*index].iter().all(|v| v.is_finite()))
                            {
                                if out.indices.len() + 3 <= max_indices {
                                    out.indices.extend([a as u32, b as u32, c as u32]);
                                    out.materials.push(material);
                                } else {
                                    out.truncated = true;
                                }
                            } else {
                                // A triangle on a vertex the file cannot place is not a triangle to draw.
                                out.dropped += 1;
                            }
                        }
                        _ => out.dropped += 1,
                    }
                }
                out.dropped += wanted - triangles;
            }
        }
    }
    out
}

fn grow(bounds: Option<Bounds>, position: [f32; 3]) -> Bounds {
    match bounds {
        Some(bounds) => Bounds {
            min: [bounds.min[0].min(position[0]), bounds.min[1].min(position[1]), bounds.min[2].min(position[2])],
            max: [bounds.max[0].max(position[0]), bounds.max[1].max(position[1]), bounds.max[2].max(position[2])],
        },
        None => Bounds { min: position, max: position },
    }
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
/// The install's `Maps` folder, matched ignoring case: a phone's copy of the game may spell it `maps`.
pub fn maps_dir(install: &Path) -> Option<std::path::PathBuf> {
    let direct = install.join("Maps");
    if direct.is_dir() {
        return Some(direct);
    }
    std::fs::read_dir(install)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.is_dir() && path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("maps")))
}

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
    // Every name that looks like a stage, uncut: the point is to see the naming itself.
    lines.push(format!("maps track*: {}", index.containing("track", usize::MAX).join(", ")));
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

/// The stage to read: the first in the list whose geometry parses **and** whose textures exist, else the first whose
/// geometry parses, drawn tinted. `attempt` returns the loaded stage and whether its pictures are there.
pub fn choose<T>(
    ids: &[String],
    limit: usize,
    mut attempt: impl FnMut(&str) -> Result<(T, bool), String>,
) -> (Option<(String, T)>, bool, Vec<String>) {
    let mut fallback: Option<(String, T)> = None;
    let mut reports = Vec::new();
    for id in ids.iter().take(limit) {
        match attempt(id) {
            Ok((loaded, textured)) => {
                reports.push(format!("{id}: {}", if textured { "textures" } else { "no pictures" }));
                if textured {
                    return (Some((id.clone(), loaded)), true, reports);
                }
                if fallback.is_none() {
                    fallback = Some((id.clone(), loaded));
                }
            }
            Err(e) => reports.push(format!("{id}: {e}")),
        }
    }
    (fallback, false, reports)
}

/// [`choose`] over the install: `probe` reads the geometry, `textures::has_pictures` says whether the pictures are there.
/// How far the stage's vertices are from a point: the 50th, 90th and 99th percentile and the farthest, in metres.
///
/// The draw distance is chosen from these numbers. At 40 m the buildings were missing from the picture while the frame
/// stayed at 30 fps, and whether 100 m brings them back is a question about where the geometry is, not about the GPU.
pub fn reach(positions: &[[f32; 3]], from: [f32; 3]) -> Option<[f32; 4]> {
    let mut distances: Vec<f32> = positions
        .iter()
        .filter(|p| p.iter().all(|value| value.is_finite()))
        .map(|p| ((p[0] - from[0]).powi(2) + (p[1] - from[1]).powi(2) + (p[2] - from[2]).powi(2)).sqrt())
        .collect();
    if distances.is_empty() {
        return None;
    }
    distances.sort_by(f32::total_cmp);
    let last = distances.len() - 1;
    let at = |share: f32| distances[(last as f32 * share).round() as usize];
    Some([at(0.5), at(0.9), at(0.99), distances[last]])
}

/// The stage ids in the order they are tried: the `stage =` setting first, then the list, without a duplicate.
///
/// `prefer_textured` stops at the first stage that reads, so the order is the whole choice: the setting has to come
/// first or it would only ever be tried after the list's own first stages.
pub fn order_ids(ids: &[String], setting: Option<&str>) -> Vec<String> {
    let mut ordered = ids.to_vec();
    if let Some(chosen) = setting {
        ordered.retain(|id| !id.eq_ignore_ascii_case(chosen));
        ordered.insert(0, chosen.to_owned());
    }
    ordered
}

pub fn prefer_textured(install: &Path, ids: &[String], limit: usize) -> (Option<(String, Loaded)>, bool, Vec<String>) {
    let maps = install.join("Maps");
    choose(ids, limit, |id| {
        let loaded = probe(install, id).map_err(|e| e.to_string())?;
        let textured = crate::textures::has_pictures(&maps, &loaded.summary.file);
        Ok((loaded, textured))
    })
}

#[cfg(test)]
mod tests {
    /// The report names the ground first and says, for each material, whether it got a picture and what colour that
    /// picture is: a white ground with a white picture needs a different fix from a ground with no picture at all.
    #[test]
    fn the_material_report_names_each_material_its_picture_and_its_colour() {
        let mut pictures = std::collections::HashMap::new();
        pictures.insert(
            7,
            crate::textures::Texture { width: 2, height: 1, levels: vec![vec![255, 255, 255, 255, 0, 0, 0, 255]] },
        );
        let mut names = std::collections::HashMap::new();
        names.insert(7, "ROAD01.dds".to_owned());
        let materials = [7u32, 7, u32::MAX];
        let lines = material_report(&materials, &pictures, &names);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[0].starts_with("7: 2 triangles (66.7%), ROAD01.dds, 2x1, average colour 0.50 0.50 0.50"),
            "{}",
            lines[0]
        );
        assert!(lines[1].contains("no texture on its draw"), "{}", lines[1]);
        assert!(lines[1].contains("NO PICTURE"), "{}", lines[1]);
    }

    #[test]
    fn nothing_here() {}
    use super::*;
    use rbr_formats::lbs;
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
        assert_eq!(count(&[], 12), Summary { bytes: 12, ..Summary::default() });
    }

    #[test]
    fn the_counts_read_as_one_short_line() {
        let summary = Summary {
            meshes: 37,
            chunks: 90,
            vertices: 12_345,
            triangles: 6_789,
            bytes: 900_000,
            ..Summary::default()
        };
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

    /// A `.lbs` with one geometry block that draws `triangles` from three vertices, framed as the format's own tests
    /// frame one: a 16-byte header, then the block's views, its render chunk and its bounds.
    fn stage_bytes(triangles: u32) -> Vec<u8> {
        fn put(rec: &mut [u8], at: usize, value: u32) {
            rec[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        fn words(values: &[u32]) -> Vec<u8> {
            values.iter().flat_map(|value| value.to_le_bytes()).collect()
        }
        fn floats(values: &[f32]) -> Vec<u8> {
            values.iter().flat_map(|value| value.to_le_bytes()).collect()
        }

        let mut record = vec![0u8; rbr_formats::lbs::RENDER_CHUNK_LEN];
        put(&mut record, 0x00, 0);
        put(&mut record, 0x04, 12);
        put(&mut record, 0x08, 5);
        put(&mut record, 0x0c, 0);
        put(&mut record, 0x10, triangles);
        put(&mut record, 0x14, 3);
        record[0x1c..0x28].copy_from_slice(&floats(&[0.5, 0.5, 0.0]));
        record[0x28..0x34].copy_from_slice(&floats(&[0.5, 0.5, 0.0]));
        record[0x35] = 1;
        put(&mut record, 0x38, 2);
        put(&mut record, 0x44, 0);
        record[0x6c] = 2;

        let mut payload = words(&[1, 0x4100_0000]);
        payload.extend(words(&[triangles * 3]));
        for _ in 0..triangles {
            payload.extend([0u8, 0, 1, 0, 2, 0]);
        }
        payload.extend(words(&[3]));
        payload.extend(floats(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
        for _ in 1..9 {
            payload.extend(words(&[0, 0]));
        }
        payload.extend(words(&[1]));
        payload.extend(&record);
        payload.extend(floats(&[0.5, 0.5, 0.0, 0.5, 0.5, 0.0]));

        let mut file = Vec::new();
        file.extend_from_slice(&8u32.to_le_bytes());
        file.extend_from_slice(&1u32.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        file.extend_from_slice(&payload);
        file
    }

    #[test]
    fn a_stage_that_is_there_parses_and_keeps_the_triangles_it_counts() {
        // The whole path at once: `Tracks.ini`'s map, the variant it resolves to, the case-insensitive file, the parse,
        // the count and the triangles the scene will draw. This is what the phone does with a real stage.
        let install = temp("parses");
        let maps = install.join("Maps");
        std::fs::create_dir_all(&maps).expect("a maps folder");
        std::fs::write(maps.join("Track-4_E.lbs"), stage_bytes(7)).expect("a stage file");
        let loaded = probe(&install, "Maps\\track-4").expect("the stage reads");
        let summary = &loaded.summary;
        assert_eq!(summary.file, "track-4_E");
        assert_eq!((summary.meshes, summary.chunks, summary.vertices, summary.triangles), (1, 1, 3, 7));
        assert_eq!(summary.counts(), "1 meshes, 7 triangles");
        assert_eq!(loaded.geometry.positions, vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        assert_eq!(loaded.geometry.triangles(), 7);
        assert_eq!(loaded.geometry.indices, [0, 1, 2].repeat(7));
        assert_eq!(loaded.geometry.dropped, 0);
        assert_eq!(loaded.geometry.bounds, Some(Bounds { min: [0.0, 0.0, 0.0], max: [1.0, 1.0, 0.0] }));
        assert!(loaded.start.is_none(), "this synthetic file has no start location");
    }

    fn render_chunk(view: usize, start_index: u32, prim_count: u32) -> lbs::RenderChunk {
        lbs::RenderChunk {
            view,
            vertex_shader: 0,
            pixel_shader: 0,
            start_index,
            prim_count,
            vertex_count: 0,
            min_index: 0,
            bounds: lbs::Bounds { center: [0.0; 3], half_extent: [0.0; 3] },
            shadow: false,
            shadow_texture: 0,
            specular: false,
            specular_texture: 0,
            textures: Vec::new(),
            vertex_constants_flag: false,
            vertex_constants: [0.0; 4],
            vertex_constants_word: 0,
            list: 1,
        }
    }

    /// A slot-0 view of `positions`, drawn by `indices`, at the format's 16-byte slot-0 stride.
    fn block<'a>(
        positions: &[[f32; 3]],
        indices: &'a [u8],
        vertices: &'a [u8],
        chunks: Vec<lbs::RenderChunk>,
    ) -> lbs::GeometryBlock<'a> {
        let mut views = [None; 9];
        views[0] = Some(lbs::Buffers {
            indices,
            vertices,
            vertex_count: positions.len(),
            stride: rbr_formats::lbs::VIEW_STRIDES[0],
        });
        lbs::GeometryBlock { views, chunks, bounds: lbs::Bounds { center: [0.0; 3], half_extent: [0.0; 3] } }
    }

    fn geometry_chunk(block: lbs::GeometryBlock<'_>) -> Vec<lbs::Chunk<'_>> {
        vec![lbs::Chunk::Geometry(lbs::Geometry { sky_value: 0, blocks: vec![block] })]
    }

    fn vertex_bytes(positions: &[[f32; 3]]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for position in positions {
            for value in position {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            bytes.extend_from_slice(&0.0f32.to_le_bytes());
        }
        bytes
    }

    /// One vertex of `stride` bytes with `uv` written at `offset`, everything else zero.
    fn vertex_with_uv(stride: usize, offset: usize, uv: [f32; 2]) -> Vec<u8> {
        let mut bytes = vec![0u8; stride];
        for (i, value) in uv.iter().enumerate() {
            let at = offset + 4 * i;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn the_maps_folder_is_found_whatever_its_case() {
        let install = std::env::temp_dir().join(format!("rbr-maps-{}", std::process::id()));
        std::fs::create_dir_all(install.join("maps")).expect("a lower-case maps folder");
        let found = maps_dir(&install).expect("maps");
        assert!(found.is_dir());
        // Windows resolves `Maps` to a folder created as `maps`, so the name is compared without case.
        let name = found.file_name().and_then(|name| name.to_str()).map(str::to_ascii_lowercase);
        assert_eq!(name.as_deref(), Some("maps"));
        std::fs::remove_dir_all(&install).ok();
        assert!(maps_dir(&install).is_none(), "no folder, nothing found");
    }

    #[test]
    fn each_slot_reads_its_texture_coordinate_where_its_layout_puts_it() {
        // Slot, stride and the offset `rbr-render`'s `slot_layout` gives that slot's TEXCOORD0.
        for (slot, stride, offset) in
            [(0usize, 16usize, None), (5, 32, Some(16)), (6, 48, Some(28)), (7, 40, Some(16)), (8, 64, Some(28))]
        {
            let bytes = offset.map_or_else(|| vec![0u8; stride], |offset| vertex_with_uv(stride, offset, [0.25, 0.75]));
            let view = rbr_formats::lbs::Buffers { indices: &[], vertices: &bytes, vertex_count: 1, stride };
            let uv = uv_at(&view, 0, slot);
            match offset {
                Some(_) => assert_eq!(uv, [0.25, 0.75], "slot {slot} reads its own texture coordinate"),
                None => assert_eq!(uv, [0.0, 0.0], "slot {slot} has none"),
            }
        }
    }

    #[test]
    fn a_texture_coordinate_outside_the_buffer_or_not_a_number_is_zero() {
        let bytes = vertex_with_uv(32, 16, [f32::NAN, 1.0]);
        let view = rbr_formats::lbs::Buffers { indices: &[], vertices: &bytes, vertex_count: 1, stride: 32 };
        assert_eq!(uv_at(&view, 0, 5), [0.0, 0.0], "not a number is not a coordinate");
        assert_eq!(uv_at(&view, 7, 5), [0.0, 0.0], "a vertex past the buffer is not a coordinate");
    }

    #[test]
    fn each_triangle_keeps_the_material_it_was_drawn_with() {
        // One block, one view, two draws: the first names texture 7, the second names 9 and 11.
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 1.0]];
        let indices = [0u8, 0, 1, 0, 2, 0, 2, 0, 1, 0, 3, 0];
        let vertices = vertex_bytes(&positions);
        let mut first = render_chunk(0, 0, 1);
        first.textures = vec![7];
        let mut second = render_chunk(0, 3, 1);
        second.textures = vec![9, 11];
        let chunks = geometry_chunk(block(&positions, &indices, &vertices, vec![first, second]));
        let drawn = drawable(&chunks);
        assert_eq!(drawn.triangles(), 2);
        assert_eq!(drawn.materials, vec![7, 9], "one material a triangle, the first texture of its draw");
        assert_eq!(drawn.distinct_materials(), 2);
    }

    #[test]
    fn a_draw_that_names_no_texture_is_marked_as_having_none() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let indices = [0u8, 0, 1, 0, 2, 0];
        let vertices = vertex_bytes(&positions);
        let chunks = geometry_chunk(block(&positions, &indices, &vertices, vec![render_chunk(0, 0, 1)]));
        let drawn = drawable(&chunks);
        assert_eq!(drawn.materials, vec![u32::MAX]);
        assert_eq!(drawn.distinct_materials(), 1);
    }

    #[test]
    fn a_blocks_chunk_becomes_the_triangles_it_names() {
        let positions = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 3.0]];
        let vertices = vertex_bytes(&positions);
        let indices = [0u8, 0, 1, 0, 2, 0];
        let chunks = geometry_chunk(block(&positions, &indices, &vertices, vec![render_chunk(0, 0, 1)]));
        let drawn = drawable(&chunks);
        assert_eq!(drawn.positions, positions, "positions are the file's, unswapped");
        assert_eq!(drawn.indices, vec![0, 1, 2]);
        assert_eq!(drawn.triangles(), 1);
        assert_eq!(drawn.dropped, 0);
        assert_eq!(drawn.bounds, Some(Bounds { min: [0.0, 0.0, 0.0], max: [2.0, 0.0, 3.0] }));
    }

    #[test]
    fn indices_are_absolute_in_their_view_and_read_from_the_chunks_start() {
        // Two triangles in one view; the chunk names the second. The indices are absolute, not relative to the start.
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let vertices = vertex_bytes(&positions);
        let indices = [0u8, 0, 1, 0, 2, 0, 2, 0, 1, 0, 0, 0];
        let chunks = geometry_chunk(block(&positions, &indices, &vertices, vec![render_chunk(0, 3, 1)]));
        let drawn = drawable(&chunks);
        assert_eq!(drawn.indices, vec![2, 1, 0], "the second triangle, as stored");
    }

    #[test]
    fn a_triangle_that_names_a_missing_vertex_is_dropped_not_drawn() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let vertices = vertex_bytes(&positions);
        let indices = [0u8, 0, 1, 0, 9, 0];
        let chunks = geometry_chunk(block(&positions, &indices, &vertices, vec![render_chunk(0, 0, 1)]));
        let drawn = drawable(&chunks);
        assert!(drawn.indices.is_empty(), "vertex 9 does not exist");
        assert_eq!(drawn.dropped, 1);
        assert_eq!(drawn.positions.len(), 3, "the vertices are still read");
    }

    #[test]
    fn a_count_past_the_index_buffer_is_dropped_without_walking_it() {
        // The chunk claims a thousand triangles, the view holds one: the rest are counted, not looped over.
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let vertices = vertex_bytes(&positions);
        let indices = [0u8, 0, 1, 0, 2, 0];
        let chunks = geometry_chunk(block(&positions, &indices, &vertices, vec![render_chunk(0, 0, 1000)]));
        let drawn = drawable(&chunks);
        assert_eq!(drawn.triangles(), 1, "only the triangle whose indices exist is drawn");
        assert_eq!(drawn.dropped, 999);
    }

    #[test]
    fn the_caps_cut_a_stage_short_instead_of_growing_without_bound() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let vertices = vertex_bytes(&positions);
        let indices = [0u8, 0, 1, 0, 2, 0];
        let chunks = geometry_chunk(block(&positions, &indices, &vertices, vec![render_chunk(0, 0, 1)]));
        let drawn = drawable_within(&chunks, 2, 3);
        assert_eq!(drawn.positions.len(), 2, "no more vertices than the cap");
        assert!(drawn.indices.is_empty(), "the triangle names the vertex the cap left out");
        assert!(drawn.truncated);
    }

    #[test]
    fn an_empty_stage_has_nothing_to_draw_and_no_view() {
        let drawn = drawable(&[]);
        assert!(drawn.indices.is_empty());
        assert_eq!(drawn.triangles(), 0);
        assert_eq!(drawn.bounds, None);
        assert_eq!(Loaded::default().view(FRAMING, f32::INFINITY), None, "nothing to look at");
    }

    #[test]
    fn the_reach_says_where_the_geometry_is() {
        let positions = [[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [4000.0, 0.0, 0.0]];
        let [p50, p90, p99, farthest] = reach(&positions, [0.0, 0.0, 0.0]).unwrap();
        assert!((1.0..=3.0).contains(&p50), "half the vertices are close: {p50}");
        assert!(p90 >= p50 && p99 >= p90 && farthest >= p99, "the percentiles only grow");
        assert_eq!(farthest, 4000.0, "one distant vertex is the farthest");
        // A vertex that is not finite is left out rather than poisoning the sort; nothing to measure is `None`.
        let mixed = [[f32::NAN, 0.0, 0.0], [5.0, 0.0, 0.0]];
        assert_eq!(reach(&mixed, [0.0, 0.0, 0.0]).map(|r| r[3]), Some(5.0));
        assert_eq!(reach(&[], [0.0, 0.0, 0.0]), None);
        assert_eq!(reach(&[[f32::INFINITY, 0.0, 0.0]], [0.0, 0.0, 0.0]), None);
    }

    #[test]
    fn the_stage_setting_is_tried_first_and_only_once() {
        let ids = vec!["track-4".to_owned(), "track-10".to_owned(), "track-24".to_owned()];
        assert_eq!(order_ids(&ids, None), ids, "without a setting the list stands");
        assert_eq!(order_ids(&ids, Some("track-24")), vec!["track-24", "track-4", "track-10"]);
        // The install spells stages as it likes, so the match ignores case and the duplicate is dropped.
        assert_eq!(order_ids(&ids, Some("TRACK-10")), vec!["TRACK-10", "track-4", "track-24"]);
        assert_eq!(order_ids(&ids, Some("track-99")), vec!["track-99", "track-4", "track-10", "track-24"]);
        assert!(order_ids(&[], Some("track-1")).len() == 1, "a setting alone is still tried");
    }

    #[test]
    fn the_start_heading_follows_the_chunks_rotation() {
        // Yaw 0 faces the stage's +z, a quarter turn faces +x, and pitch tips the forward down.
        let level = start_forward([0.0, 0.0, 0.0]).expect("a heading");
        assert!((level[2] - 1.0).abs() < 1e-6 && level[0].abs() < 1e-6, "yaw 0 faces +z: {level:?}");
        let right = start_forward([0.0, std::f32::consts::FRAC_PI_2, 0.0]).expect("a heading");
        assert!((right[0] - 1.0).abs() < 1e-6, "a quarter turn faces +x: {right:?}");
        let down = start_forward([std::f32::consts::FRAC_PI_4, 0.0, 0.0]).expect("a heading");
        assert!(down[1] < -0.7, "a positive pitch looks down: {down:?}");
        assert!(start_forward([f32::NAN, f32::NAN, 0.0]).is_none(), "a nonsense rotation gives no heading");
    }

    #[test]
    fn the_draw_distance_holds_the_far_plane_down() {
        // track-10 spans 2.8 by 3.3 km and its start pose puts the far corner 4 km away: the fit alone asked for
        // 4400 m and every frame drew the whole stage, whatever the quality level said.
        let bounds = Bounds { min: [-1520.0, -34.7, -1563.6], max: [1323.3, -13.4, 1719.9] };
        let loaded = Loaded {
            geometry: Drawable { bounds: Some(bounds), ..Drawable::default() },
            start: Some([-1144.4, -27.4, -1420.3]),
            start_forward: None,
            ..Loaded::default()
        };
        let fitted = loaded.view(FRAMING, f32::INFINITY).expect("a view");
        assert!(fitted.far > 4000.0, "the fit alone is {} m", fitted.far);
        let held = loaded.view(FRAMING, 40.0).expect("a view");
        assert_eq!(held.far, 40.0, "the draw distance wins");
        assert_eq!(held.eye, fitted.eye, "only the far plane changes");
        // A draw distance that is zero, negative or not a number still leaves a usable frustum.
        for nonsense in [0.0, -5.0, f32::NAN] {
            let view = loaded.view(FRAMING, nonsense).expect("a view");
            assert!(view.far > view.near, "far {} near {}", view.far, view.near);
        }
    }

    #[test]
    fn the_bounds_give_the_centre_size_and_radius() {
        let bounds = Bounds { min: [-1.0, 2.0, 3.0], max: [9.0, 6.0, 13.0] };
        assert_eq!(bounds.centre(), [4.0, 4.0, 8.0]);
        assert_eq!(bounds.size(), [10.0, 4.0, 10.0]);
        assert!((bounds.radius() - 216f32.sqrt() * 0.5).abs() < 1e-5, "half the diagonal");
    }

    #[test]
    fn the_view_frames_the_whole_stage_box() {
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [10.0, 4.0, 10.0] };
        let loaded = Loaded { geometry: Drawable { bounds: Some(bounds), ..Drawable::default() }, ..Loaded::default() };
        let view = loaded.view(FRAMING, f32::INFINITY).expect("the box is a view");
        assert_eq!(view.target, bounds.centre(), "the camera looks at the box's centre");
        let offset = [view.eye[0] - view.target[0], view.eye[1] - view.target[1], view.eye[2] - view.target[2]];
        let distance = (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt();
        // 60 degrees of vertical field of view fits a sphere of `radius` from 2 * radius away.
        assert!((distance - 2.0 * bounds.radius()).abs() < 1e-3, "distance {distance}");
        assert!(view.eye[1] > bounds.max[1], "the eye is above the box");
        assert!(view.eye[0] != view.target[0] && view.eye[2] != view.target[2], "not straight down");
        assert!(view.near > 0.0 && view.near < distance - bounds.radius(), "the near plane is before the box");
        assert!(view.far > distance + bounds.radius(), "the far plane is past the box");
        // The framing multiplier pulls back; out of range and non-finite values are clamped, never a broken camera.
        let farther = loaded.view(2.0, f32::INFINITY).expect("a view");
        assert!(farther.near > view.near);
        assert!((farther.far - view.far).abs() > 1.0);
        assert_eq!(
            loaded.view(0.0, f32::INFINITY).expect("a view").eye,
            loaded.view(0.25, f32::INFINITY).expect("a view").eye
        );
        assert_eq!(
            loaded.view(99.0, f32::INFINITY).expect("a view").eye,
            loaded.view(4.0, f32::INFINITY).expect("a view").eye
        );
        assert_eq!(loaded.view(f32::NAN, f32::INFINITY).expect("a view").eye, view.eye);
    }

    #[test]
    fn a_stage_with_a_start_is_seen_from_the_start_looking_into_it() {
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [100.0, 10.0, 200.0] };
        let start = [0.0, 0.0, 0.0];
        let loaded = Loaded {
            geometry: Drawable { bounds: Some(bounds), ..Drawable::default() },
            start: Some(start),
            start_forward: None,
            ..Loaded::default()
        };
        let view = loaded.view(FRAMING, f32::INFINITY).expect("a view");
        let behind = ((start[0] - view.eye[0]).powi(2) + (start[2] - view.eye[2]).powi(2)).sqrt();
        assert!((behind - BACK_OFF).abs() < 1e-3, "the eye is {behind} m behind the start");
        assert!((view.eye[1] - (start[1] + EYE_HEIGHT)).abs() < 1e-6, "the eye is a driver's height above it");
        assert!(view.target[2] > start[2], "the view looks into the stage: {:?}", view.target);
        assert_eq!(view.near, NEAR);
        let far_corner = bounds.max;
        let offset = [far_corner[0] - view.eye[0], far_corner[1] - view.eye[1], far_corner[2] - view.eye[2]];
        let distance = (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt();
        assert!(view.far > distance, "far {} reaches the farthest corner at {distance}", view.far);
        // The framing multiplier pulls the eye back, and out of range or non-finite values are clamped.
        let farther = loaded.view(2.0, f32::INFINITY).expect("a view");
        assert!(farther.eye[2] < view.eye[2], "framing 2 is farther back");
        assert_eq!(
            loaded.view(0.0, f32::INFINITY).expect("a view").eye,
            loaded.view(0.25, f32::INFINITY).expect("a view").eye
        );
        assert_eq!(loaded.view(f32::NAN, f32::INFINITY).expect("a view").eye, view.eye);
    }

    #[test]
    fn a_start_in_the_middle_of_the_box_looks_along_the_games_forward() {
        let bounds = Bounds { min: [-10.0, 0.0, -10.0], max: [10.0, 10.0, 10.0] };
        let loaded = Loaded {
            geometry: Drawable { bounds: Some(bounds), ..Drawable::default() },
            start: Some([0.0, 0.0, 0.0]),
            start_forward: None,
            ..Loaded::default()
        };
        let view = loaded.view(FRAMING, f32::INFINITY).expect("a view");
        assert!((view.eye[2] + BACK_OFF).abs() < 1e-3, "behind the start on -Z: {:?}", view.eye);
        assert!(view.target[2] > 0.0, "and looking along +Z");
    }

    #[test]
    fn a_start_that_is_not_a_number_falls_back_to_the_box() {
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [10.0, 4.0, 10.0] };
        let loaded = Loaded {
            geometry: Drawable { bounds: Some(bounds), ..Drawable::default() },
            start: Some([f32::NAN, 0.0, 0.0]),
            start_forward: None,
            ..Loaded::default()
        };
        let view = loaded.view(FRAMING, f32::INFINITY).expect("a view");
        assert!(view.eye[1] > bounds.max[1], "the box fit puts the eye above it");
        assert_eq!(view.target, bounds.centre());
    }

    #[test]
    fn a_non_finite_vertex_is_kept_out_of_the_box() {
        let positions = [[0.0, 0.0, 0.0], [f32::NAN, 1.0, 2.0], [0.0, 0.0, 3.0]];
        let vertices = vertex_bytes(&positions);
        let indices = [0u8, 0, 1, 0, 2, 0];
        let chunks = geometry_chunk(block(&positions, &indices, &vertices, vec![render_chunk(0, 0, 1)]));
        let drawn = drawable(&chunks);
        assert_eq!(drawn.non_finite, 1);
        assert_eq!(drawn.positions.len(), 3, "the vertex is still submitted as the file holds it");
        assert!(drawn.indices.is_empty(), "a triangle on the NaN vertex is not drawn");
        assert_eq!(drawn.dropped, 1);
        assert_eq!(drawn.bounds, Some(Bounds { min: [0.0, 0.0, 0.0], max: [0.0, 0.0, 3.0] }), "the NaN is no corner");
        assert!(drawn.bounds.is_some_and(|bounds| bounds.centre().iter().all(|value| value.is_finite())));
    }

    #[test]
    fn a_tracks_ini_name_gives_its_map_number() {
        assert_eq!(map_number("Maps\\track-4"), Some(4));
        assert_eq!(map_number("\"Maps\\track-4\""), Some(4));
        assert_eq!(map_number("track-4_O"), Some(4));
        assert_eq!(map_number("Track-101_O"), Some(101));
        assert_eq!(map_number("Clouds"), None);
        assert_eq!(map_number("Maps\\Clouds"), None);
    }

    #[test]
    fn the_variants_are_the_letters_the_install_has() {
        // The A04e's install: several letters per map, and files of other maps that must not be counted.
        let install = temp("variants");
        let maps = install.join("Maps");
        std::fs::create_dir_all(&maps).expect("a maps folder");
        for name in ["Track-4_O.lbs", "track-4_M.lbs", "track-4_E.ini", "track-40_O.lbs", "track-4_O.trk", "Clouds.lbs"]
        {
            std::fs::write(maps.join(name), b"x").expect("a file");
        }
        let index = Index::of(&maps);
        assert_eq!(variants(&index, 4), vec!['M', 'O'], "only .lbs, only map 4, sorted");
        assert_eq!(variants(&index, 40), vec!['O']);
        assert!(variants(&index, 5).is_empty());
    }

    #[test]
    fn the_lowest_letter_is_the_variant_the_desktop_loads() {
        // Catalog::scan sorts a map's stages by letter and the launcher loads the first.
        let install = temp("lowest");
        let maps = install.join("Maps");
        std::fs::create_dir_all(&maps).expect("a maps folder");
        for name in ["track-4_O.lbs", "track-4_N.lbs", "track-4_S.lbs"] {
            std::fs::write(maps.join(name), b"x").expect("a file");
        }
        let index = Index::of(&maps);
        assert_eq!(resolve(&index, "Maps\\track-4").as_deref(), Ok("track-4_N"));
    }

    #[test]
    fn a_map_with_no_variant_says_so() {
        let install = temp("no-variant");
        let maps = install.join("Maps");
        std::fs::create_dir_all(&maps).expect("a maps folder");
        std::fs::write(maps.join("track-5.ini"), b"x").expect("a file");
        let index = Index::of(&maps);
        let error = resolve(&index, "Maps\\track-5").expect_err("no .lbs for map 5");
        assert!(error.contains("no track-5_<letter>.lbs"), "{error}");
        assert!(error.contains("1 files"), "{error}");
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
        std::fs::write(maps.join("Track-4_E.LBS"), b"not really a stage").expect("a stage file");
        let error = probe(&install, "Maps\\track-4").expect_err("garbage is not geometry");
        assert!(error.contains("lbs::parse"), "{error}");
        assert!(error.contains("Track-4_E.LBS"), "the error names the file it read: {error}");
    }

    #[test]
    fn a_stage_that_is_not_there_says_how_many_files_the_folder_holds() {
        let install = temp("case-missing");
        let maps = install.join("Maps");
        std::fs::create_dir_all(&maps).expect("a maps folder");
        std::fs::write(maps.join("Clouds.lbs"), b"x").expect("a file");
        let error = probe(&install, "Maps\\track-4").expect_err("no such stage");
        assert!(error.contains("no track-4_<letter>.lbs"), "{error}");
        assert!(error.contains("1 files"), "the folder was listed: {error}");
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
        let (winner, textured, reports) = prefer_textured(&install, &ids, 8);
        assert!(winner.is_none(), "neither stage is there");
        assert!(!textured, "nothing to texture");
        assert_eq!(reports.len(), 2, "{reports:?}");
        assert!(reports.iter().all(|report| report.contains("lbs")), "{reports:?}");
    }

    #[test]
    fn the_first_stage_with_pictures_wins_over_an_earlier_one_without() {
        let ids: Vec<String> = ["track-1", "track-2", "track-3"].iter().map(|id| (*id).to_owned()).collect();
        let (winner, textured, reports) = choose(&ids, 8, |id| match id {
            "track-1" => Ok(("one", false)),
            "track-2" => Err("did not read".to_owned()),
            _ => Ok(("three", true)),
        });
        assert_eq!(winner.map(|(id, _)| id), Some("track-3".to_owned()));
        assert!(textured);
        assert_eq!(reports, vec!["track-1: no pictures", "track-2: did not read", "track-3: textures"]);
    }

    #[test]
    fn with_no_pictures_anywhere_the_first_that_reads_is_kept_tinted() {
        let ids: Vec<String> = ["track-1", "track-2", "track-3"].iter().map(|id| (*id).to_owned()).collect();
        let (winner, textured, reports) = choose(&ids, 2, |id| match id {
            "track-1" => Err("did not read".to_owned()),
            _ => Ok(("two", false)),
        });
        assert_eq!(winner.map(|(id, _)| id), Some("track-2".to_owned()));
        assert!(!textured, "tinted, not textured");
        assert_eq!(reports.len(), 2, "the limit stops the walk");
    }
}
