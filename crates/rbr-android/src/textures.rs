//! The stage's textures, for the phone: the `*_textures.rbz` archive, DDS decoded to RGBA8, downscaled to a side the
//! GPU can hold, mipmapped, and counted against a byte budget.
//!
//! Nothing here draws. A texture that cannot be read is `None`, and the caller falls back to the material's tint, so one
//! bad file never takes the stage with it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The largest side a texture is uploaded at, in texels.
pub const MAX_SIDE: u32 = 4096;
/// The most RGBA8 the stage's textures may take, mip levels included. The A04e shares its memory with everything else.
pub const BUDGET: usize = 128 * 1024 * 1024;

/// One texture, decoded, with its mip chain: level 0 is `width` × `height`, each level half of the one before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub levels: Vec<Vec<u8>>,
}

impl Texture {
    /// The bytes all the levels take.
    pub fn bytes(&self) -> usize {
        self.levels.iter().map(Vec::len).sum()
    }

    /// The average colour of the picture, 0 to 1 a channel: what tells a white ground from a ground with no picture.
    pub fn average(&self) -> [f32; 3] {
        let Some(pixels) = self.levels.first() else { return [0.0; 3] };
        let texels = (self.width as usize * self.height as usize).max(1);
        let mut sum = [0u64; 3];
        for texel in pixels.chunks_exact(4).take(texels) {
            for (channel, value) in sum.iter_mut().zip(texel) {
                *channel += u64::from(*value);
            }
        }
        let count = pixels.len().div_ceil(4).min(texels).max(1) as f32 * 255.0;
        [sum[0] as f32 / count, sum[1] as f32 / count, sum[2] as f32 / count]
    }

    /// The side the upload uses.
    pub fn side(&self) -> u32 {
        self.width.max(self.height)
    }
}

/// What a load found: the textures by material id, and a line for the log about each one that was left out.
#[derive(Debug, Default)]
pub struct Loaded {
    pub textures: HashMap<u32, Texture>,
    pub loaded: usize,
    pub skipped: Vec<String>,
    pub bytes: usize,
    /// The archive's first entries as stored, and the paths the loader asked for: the two halves of a name that does not
    /// match, printed side by side.
    pub entries: Vec<String>,
    pub asked: Vec<String>,
    /// The entries that matched, as stored, one a material.
    pub matched: Vec<String>,
    /// How many pictures the stage's own folder holds, every subfolder counted: zero when there is no folder.
    pub folder: usize,
}

impl Loaded {
    /// A log line: what loaded, what did not and why, and the memory the textures take.
    pub fn report(&self) -> String {
        format!(
            "textures: {} loaded, {} skipped, {} MiB (budget {} MiB), {} pictures in the stage's folder{}",
            self.loaded,
            self.skipped.len(),
            self.bytes / (1024 * 1024),
            BUDGET / (1024 * 1024),
            self.folder,
            if self.skipped.is_empty() { String::new() } else { format!(": {}", self.skipped.join("; ")) }
        )
    }
}

/// The names a stage's `.ini` may have, in the order to try them.
///
/// The stage's key carries its weather letter (`track-10_O`) and the retail `.ini` beside it does not (`track-10.ini`),
/// so the key's own name is tried first and the letter-less one after it.
pub fn ini_names(key: &str) -> Vec<String> {
    let mut names = vec![format!("{key}.ini")];
    if let Some(at) = key.rfind('_') {
        names.push(format!("{}.ini", &key[..at]));
    }
    names
}

/// The texture file names a stage's `.ini` gives, by `TextureInfo` index.
pub fn texture_names(sections: &[rbr_formats::ini::Section]) -> HashMap<u32, String> {
    let Some(info) = sections.iter().find(|section| section.name.eq_ignore_ascii_case("TextureInfo")) else {
        return HashMap::new();
    };
    info.entries
        .iter()
        .filter_map(|(key, value)| {
            let index = key.strip_prefix("Texture")?.parse().ok()?;
            Some((index, value.clone()))
        })
        .collect()
}

/// A DDS file as RGBA8, or why it was not read.
///
/// `rbr_formats::dds` reads the header and the levels; the block-compressed levels retail uses are expanded here, because
/// the phone uploads RGBA8 and not BC textures (Adreno's BC support is not something to bet the stage on).
pub fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    use rbr_formats::dds::Format;
    let dds = rbr_formats::dds::parse(bytes).map_err(|e| format!("dds: {e}"))?;
    let (width, height) = (dds.width, dds.height);
    let level = dds.levels().into_iter().next().ok_or("dds: no level")?;
    let pixels = match dds.format {
        Format::Rgba8 => rbr_formats::dds::to_rgba8(bytes).ok_or("dds: rgba8 not decoded")?,
        Format::Dxt1 => blocks(level.data, width, height, 8, |block, out| dxt_colour(block, out, false)),
        Format::Dxt3 => blocks(level.data, width, height, 16, |block, out| {
            dxt_alpha_explicit(&block[0..8], out);
            dxt_colour(&block[8..16], out, true);
        }),
        Format::Dxt5 => blocks(level.data, width, height, 16, |block, out| {
            dxt_alpha_interpolated(&block[0..8], out);
            dxt_colour(&block[8..16], out, true);
        }),
        Format::Bc7 => return Err("dds: bc7 not decoded".to_owned()),
    };
    let expected = width as usize * height as usize * 4;
    if pixels.len() != expected {
        return Err(format!("dds: {} bytes for {width}x{height}", pixels.len()));
    }
    Ok((width, height, pixels))
}

/// `bytes` as RGBA8 texels, four a block edge, each block written by `block`.
fn blocks(bytes: &[u8], width: u32, height: u32, block_len: usize, block: impl Fn(&[u8], &mut [u8])) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0u8; w * h * 4];
    for by in 0..h.div_ceil(4) {
        for bx in 0..w.div_ceil(4) {
            let at = (by * w.div_ceil(4) + bx) * block_len;
            let Some(block_bytes) = bytes.get(at..at + block_len) else { continue };
            let mut texels = [0u8; 64];
            block(block_bytes, &mut texels);
            for y in 0..4 {
                for x in 0..4 {
                    let (px, py) = (bx * 4 + x, by * 4 + y);
                    if px >= w || py >= h {
                        continue;
                    }
                    let source = (y * 4 + x) * 4;
                    let target = (py * w + px) * 4;
                    out[target..target + 4].copy_from_slice(&texels[source..source + 4]);
                }
            }
        }
    }
    out
}

/// An RGB565 colour as RGBA8.
fn rgb565(value: u16) -> [u8; 3] {
    let r = (value >> 11) & 0x1F;
    let g = (value >> 5) & 0x3F;
    let b = value & 0x1F;
    [((r * 255 + 15) / 31) as u8, ((g * 255 + 31) / 63) as u8, ((b * 255 + 15) / 31) as u8]
}

/// A DXT1 colour block: two 565 colours and 16 two-bit indices, four colours when `c0 > c1` and three plus transparent
/// black otherwise; `opaque` forces the four-colour form, as DXT3 and DXT5 do.
fn dxt_colour(block: &[u8], out: &mut [u8], opaque: bool) {
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let (a, b) = (rgb565(c0), rgb565(c1));
    let mix = |x: [u8; 3], y: [u8; 3], wx: u32, wy: u32, total: u32| -> [u8; 3] {
        std::array::from_fn(|i| ((u32::from(x[i]) * wx + u32::from(y[i]) * wy) / total) as u8)
    };
    let four = opaque || c0 > c1;
    let palette: [[u8; 4]; 4] = if four {
        [
            [a[0], a[1], a[2], 255],
            [b[0], b[1], b[2], 255],
            {
                let c = mix(a, b, 2, 1, 3);
                [c[0], c[1], c[2], 255]
            },
            {
                let c = mix(a, b, 1, 2, 3);
                [c[0], c[1], c[2], 255]
            },
        ]
    } else {
        [
            [a[0], a[1], a[2], 255],
            [b[0], b[1], b[2], 255],
            {
                let c = mix(a, b, 1, 1, 2);
                [c[0], c[1], c[2], 255]
            },
            [0, 0, 0, 0],
        ]
    };
    let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    for texel in 0..16 {
        let which = ((indices >> (2 * texel)) & 3) as usize;
        out[texel * 4..texel * 4 + 4].copy_from_slice(&palette[which]);
    }
}

/// A DXT3 alpha block: four bits a texel, straight.
fn dxt_alpha_explicit(block: &[u8], out: &mut [u8]) {
    for texel in 0..16 {
        let byte = block[texel / 2];
        let nibble = if texel % 2 == 0 { byte & 0x0F } else { byte >> 4 };
        out[texel * 4 + 3] = nibble * 17;
    }
}

/// A DXT5 alpha block: two endpoints and 16 three-bit indices.
fn dxt_alpha_interpolated(block: &[u8], out: &mut [u8]) {
    let (a0, a1) = (block[0], block[1]);
    let mut palette = [0u8; 8];
    palette[0] = a0;
    palette[1] = a1;
    if a0 > a1 {
        for i in 1..7 {
            palette[i + 1] = ((u32::from(a0) * (7 - i as u32) + u32::from(a1) * i as u32) / 7) as u8;
        }
    } else {
        for i in 1..5 {
            palette[i + 1] = ((u32::from(a0) * (5 - i as u32) + u32::from(a1) * i as u32) / 5) as u8;
        }
        palette[6] = 0;
        palette[7] = 255;
    }
    let mut bits = 0u64;
    for (i, byte) in block[2..8].iter().enumerate() {
        bits |= u64::from(*byte) << (8 * i);
    }
    for texel in 0..16 {
        let which = ((bits >> (3 * texel)) & 7) as usize;
        out[texel * 4 + 3] = palette[which];
    }
}

/// `pixels` halved until neither side is past [`MAX_SIDE`], by averaging each 2×2 block.
pub fn downscale(width: u32, height: u32, pixels: Vec<u8>) -> (u32, u32, Vec<u8>) {
    downscale_to(width, height, pixels, MAX_SIDE)
}

/// `pixels` halved until neither side is past `side`: a car's livery is read at a smaller side than a stage's pictures,
/// because the car is metres away and the phone has the stage in memory already.
pub fn downscale_to(mut width: u32, mut height: u32, mut pixels: Vec<u8>, side: u32) -> (u32, u32, Vec<u8>) {
    while width.max(height) > side {
        let (w, h) = ((width / 2).max(1), (height / 2).max(1));
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0u32; 4];
                for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let (sx, sy) = ((2 * x + dx).min(width - 1), (2 * y + dy).min(height - 1));
                    let at = (sy as usize * width as usize + sx as usize) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(pixels[at + channel]);
                    }
                }
                for total in sum.iter() {
                    out.push((total / 4) as u8);
                }
            }
        }
        (width, height, pixels) = (w, h, out);
    }
    (width, height, pixels)
}

/// The mip chain of `pixels`, each level half the one before down to 1×1.
pub fn mips(width: u32, height: u32, pixels: Vec<u8>) -> Vec<Vec<u8>> {
    let mut levels = vec![pixels];
    let (mut width, mut height) = (width, height);
    while width > 1 || height > 1 {
        let (w, h) = ((width / 2).max(1), (height / 2).max(1));
        let last = levels.last().expect("a level");
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0u32; 4];
                for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let (sx, sy) = ((2 * x + dx).min(width - 1), (2 * y + dy).min(height - 1));
                    let at = (sy as usize * width as usize + sx as usize) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(last[at + channel]);
                    }
                }
                for total in sum.iter() {
                    out.push((total / 4) as u8);
                }
            }
        }
        levels.push(out);
        (width, height) = (w, h);
    }
    levels
}

/// The textures, shrunk until their bytes fit [`BUDGET`]: the largest is halved and re-mipped, again and again. The
/// smallest kept side is 16 texels; a texture that would go below that is dropped and reported instead.
pub fn fit_budget(mut textures: HashMap<u32, Texture>, skipped: &mut Vec<String>) -> HashMap<u32, Texture> {
    loop {
        let bytes: usize = textures.values().map(Texture::bytes).sum();
        if bytes <= BUDGET {
            return textures;
        }
        let Some((&id, largest)) = textures.iter().max_by_key(|(_, texture)| texture.side()) else {
            return textures;
        };
        if largest.side() <= 16 {
            textures.remove(&id);
            skipped.push(format!("texture {id}: dropped to stay inside the budget"));
            continue;
        }
        let level0 = largest.levels.first().cloned().unwrap_or_default();
        let (width, height, pixels) = halve(largest.width, largest.height, level0);
        let texture = Texture { width, height, levels: mips(width, height, pixels) };
        textures.insert(id, texture);
    }
}

/// One halving of `pixels` (a 2×2 average), the same filter [`mips`] uses.
fn halve(width: u32, height: u32, pixels: Vec<u8>) -> (u32, u32, Vec<u8>) {
    let (w, h) = ((width / 2).max(1), (height / 2).max(1));
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let (sx, sy) = ((2 * x + dx).min(width - 1), (2 * y + dy).min(height - 1));
                let at = (sy as usize * width as usize + sx as usize) * 4;
                for (channel, total) in sum.iter_mut().enumerate() {
                    *total += u32::from(pixels[at + channel]);
                }
            }
            for total in sum.iter() {
                out.push((total / 4) as u8);
            }
        }
    }
    (w, h, out)
}

/// The paths to try for a `[TextureInfo]` name, in the order the desktop's loader would: the three weather folders, with
/// and without the ground wear folder, in the extensions an archive may hold (`.dds`, and the `.tga` the `.ini` names),
/// and — for an archive that stores entries without the stage's folder — the entry alone.
pub fn candidates(stage: &str, name: &str) -> Vec<String> {
    let stem = rbr_formats::stage_textures::stem(name);
    let mut out = Vec::new();
    for weather in ["dry", "damp", "wet"] {
        for wear in [None, Some("new")] {
            for extension in ["dds", "tga", "png"] {
                let inner = match wear {
                    Some(wear) => format!("{weather}\\{wear}\\{stem}.{extension}"),
                    None => format!("{weather}\\{stem}.{extension}"),
                };
                out.push(format!("{stage}_textures\\{inner}"));
                out.push(inner);
            }
        }
    }
    out
}

/// An entry name reduced to what two names must share to be the same entry: lower case, one separator.
fn normal(name: &str) -> String {
    name.replace('/', "\\").to_ascii_lowercase()
}

/// The loose file a request names, under `maps`: `track-4_E_textures\dry\ROAD01.dds` is
/// `<maps>/track-4_E_textures/dry/ROAD01.dds`, each part matched ignoring case.
///
/// The retail stages keep their pictures this way — the `*_textures.rbz` beside them holds only the shadow and the folder
/// structure — so an archive miss is not a missing texture until the folder has been tried.
pub fn loose(maps: &Path, request: &str) -> Option<std::path::PathBuf> {
    let mut path = maps.to_path_buf();
    for part in request.split(['\\', '/']).filter(|part| !part.is_empty()) {
        path = find(&path, part)?;
    }
    path.is_file().then_some(path)
}

/// Every picture in the stage's folder by its stem, walked through every subfolder it has.
///
/// The installs keep their pictures in `<stage>_textures/<weather>/<wear>/<name>.dds` — `dry/new`, `damp`, `wet/normal`
/// and whatever else the pack ships — so the subfolders are discovered, not guessed from a list. A name found twice
/// keeps the first in sorted order, which is the top of the folder before its subfolders.
pub fn loose_index(maps: &Path, stage: &str) -> HashMap<String, std::path::PathBuf> {
    let mut index = HashMap::new();
    let Some(folder) = find(maps, &format!("{stage}_textures")) else { return index };
    let mut stack = vec![folder];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut paths: Vec<std::path::PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().and_then(|name| name.to_str()).is_some_and(is_image) {
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                    index.entry(stem.to_ascii_lowercase()).or_insert(path);
                }
            }
        }
    }
    index
}

/// The entry of `parent` named `name`, ignoring case: the phone's storage is not the place to bet on a case.
pub fn find(parent: &Path, name: &str) -> Option<std::path::PathBuf> {
    std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|candidate| candidate.file_name().is_some_and(|file| file.eq_ignore_ascii_case(name)))
}

/// The stage's picture folder as the log should show it: its subfolders and the first files in each.
///
/// The loader asks for `<stage>_textures\dry\<name>.dds`, which is worth nothing if the install's folder is shaped
/// otherwise — and only the log can say which shape it has. Names and sizes only: no picture is read.
pub fn folder_detail(maps: &Path, stage: &str) -> Vec<String> {
    let name = format!("{stage}_textures");
    let Some(folder) = find(maps, &name) else {
        return vec![format!("textures: no {name} folder in {}", maps.display())];
    };
    let mut lines = Vec::new();
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for path in std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            dirs.push(path);
        } else {
            files.push(path);
        }
    }
    dirs.sort();
    files.sort();
    let short = |path: &std::path::Path| {
        let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
        format!("{} ({} KiB)", path.file_name().unwrap_or_default().to_string_lossy(), size / 1024)
    };
    lines.push(format!(
        "textures: folder {}: {} subfolders ({}), {} files at the top ({}), {} in all",
        folder.display(),
        dirs.len(),
        dirs.iter()
            .take(12)
            .map(|d| d.file_name().unwrap_or_default().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(", "),
        files.len(),
        files.iter().take(20).map(|f| short(f)).collect::<Vec<_>>().join(", "),
        count_files(&folder)
    ));
    for dir in dirs.iter().take(12) {
        let mut inner: Vec<std::path::PathBuf> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        inner.sort();
        lines.push(format!(
            "textures: folder {}/{}: {} files, first {}",
            folder.file_name().unwrap_or_default().to_string_lossy(),
            dir.file_name().unwrap_or_default().to_string_lossy(),
            inner.len(),
            inner.iter().take(20).map(|file| short(file)).collect::<Vec<_>>().join(", ")
        ));
    }
    lines
}

/// The files under `dir`, counting its subfolders too.
fn count_files(dir: &Path) -> usize {
    let mut count = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                count += 1;
            }
        }
    }
    count
}

/// What the install holds that could carry textures, as log lines: the `*_textures` folders with their file counts, and
/// the archives with their entry counts. Names and counts only.
pub fn describe(maps: &Path) -> Vec<String> {
    let mut lines = Vec::new();
    let Ok(entries) = std::fs::read_dir(maps) else {
        return vec![format!("textures: {} is not readable", maps.display())];
    };
    let mut folders = Vec::new();
    let mut archives = Vec::new();
    for path in entries.flatten().map(|entry| entry.path()) {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_ascii_lowercase();
        if path.is_dir() {
            if name.ends_with("_textures") || name == "textures" {
                folders.push((name, path));
            }
        } else if name.ends_with(".rbz") {
            archives.push((name, path));
        }
    }
    // The names only: counting every picture in every stage's folder is a walk of thousands of files on the phone's
    // storage, and it ran on every start. The chosen stage's own folder is counted, in `folder_detail`.
    for (name, _) in &folders {
        lines.push(format!("textures: folder {name}"));
    }
    for (name, path) in &archives {
        let count = rbr_formats::rbz::open(path).map_or_else(|_| "unreadable".to_owned(), |zip| zip.len().to_string());
        lines.push(format!("textures: archive {name}: {count} entries"));
    }
    lines
}

/// One archive's name, entry count and how many of its entries are images.
#[derive(Clone)]
pub struct ArchiveInfo {
    pub name: String,
    pub entries: usize,
    pub images: usize,
}

/// Whether an archive entry names a picture.
pub fn is_image(entry: &str) -> bool {
    let lower = entry.to_ascii_lowercase();
    lower.ends_with(".dds") || lower.ends_with(".tga") || lower.ends_with(".png")
}

/// Reads an archive's entry count and image count. `None` when it will not open.
pub fn archive_info(path: &Path) -> Option<ArchiveInfo> {
    let zip = rbr_formats::rbz::open(path).ok()?;
    let names: Vec<String> = zip.file_names().filter_map(|name| name.ok()).map(|name| name.into_owned()).collect();
    Some(ArchiveInfo {
        name: path.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_owned(),
        entries: names.len(),
        images: names.iter().filter(|name| is_image(name)).count(),
    })
}

/// The archives in `dir` whose names end with `suffix`, ignoring case.
pub fn archives_in(dir: &Path, suffix: &str) -> Vec<ArchiveInfo> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<ArchiveInfo> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.to_ascii_lowercase().ends_with(&suffix.to_ascii_lowercase()))
        })
        .filter_map(|path| archive_info(&path))
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// A survey of where pictures could be, names and counts only: every stage archive with its image count, the smallest
/// and largest twenty, whether this stage is an outlier, the other archives of the install, and one archive with pictures
/// decoded through the loader to prove the loader itself works.
pub fn survey(maps: &Path, install: &Path) -> Vec<String> {
    let mut lines = Vec::new();
    let stages = archives_in(maps, "_textures.rbz");
    let with_images = stages.iter().filter(|info| info.images > 0).count();
    let empty = stages.len() - with_images;
    lines.push(format!(
        "textures: survey: {} stage archives in Maps, {with_images} hold images, {empty} hold none",
        stages.len()
    ));
    if let Some(ours) = stages.iter().find(|info| info.name.eq_ignore_ascii_case("track-4_E_textures.rbz")) {
        let rank = stages.iter().filter(|info| info.images > ours.images).count();
        lines.push(format!(
            "textures: survey: {} holds {} entries, {} images — {}th largest of {} ({})",
            ours.name,
            ours.entries,
            ours.images,
            rank + 1,
            stages.len(),
            if ours.images == 0 && with_images > 0 {
                "an outlier: other stages do hold images"
            } else {
                "not an outlier"
            }
        ));
    }
    let mut sorted = stages.clone();
    sorted.sort_by_key(|info| (info.images, info.entries, info.name.clone()));
    let show = |lines: &mut Vec<String>, label: &str, slice: &[ArchiveInfo]| {
        for info in slice {
            lines.push(format!(
                "textures: survey: {label} {} — {} entries, {} images",
                info.name, info.entries, info.images
            ));
        }
    };
    show(&mut lines, "smallest", &sorted[..sorted.len().min(20)]);
    if sorted.len() > 20 {
        let from = sorted.len().saturating_sub(20).max(20);
        show(&mut lines, "largest", &sorted[from..]);
    }
    for (label, dir) in
        [("root", install.to_path_buf()), ("Textures", install.join("Textures")), ("Data", install.join("Data"))]
    {
        let others = archives_in(&dir, ".rbz");
        let images: usize = others.iter().map(|info| info.images).sum();
        lines.push(format!(
            "textures: survey: {label} {}: {} archives, {images} images in all",
            dir.display(),
            others.len()
        ));
        for info in others.iter().take(20) {
            lines.push(format!(
                "textures: survey: {label} {} — {} entries, {} images",
                info.name, info.entries, info.images
            ));
        }
    }
    // The loader, on an archive that does hold pictures: the same decode path the stage's materials take.
    if let Some(best) = stages.iter().filter(|info| info.images > 0).max_by_key(|info| info.images) {
        let path = maps.join(&best.name);
        if let Ok(mut zip) = rbr_formats::rbz::open(&path) {
            let names: Vec<String> = zip
                .file_names()
                .filter_map(|name| name.ok())
                .map(|name| name.into_owned())
                .filter(|name| is_image(name))
                .collect();
            if let Some(entry) = names.first().cloned() {
                let read = rbr_formats::rbz::by_name(&mut zip, &entry).ok().and_then(|mut file| {
                    let mut bytes = Vec::new();
                    std::io::Read::read_to_end(&mut file, &mut bytes).ok().map(|_| bytes)
                });
                match read.map(|bytes| decode(&bytes)) {
                    Some(Ok((width, height, _))) => lines.push(format!(
                        "textures: proof: {} {} decoded {width}x{height}: the loader works on an archive that has pictures",
                        best.name, entry
                    )),
                    Some(Err(e)) => lines.push(format!("textures: proof: {} {entry}: {e}", best.name)),
                    None => lines.push(format!("textures: proof: {} {entry} could not be read", best.name)),
                }
            }
        }
    } else {
        lines.push("textures: proof: no archive in Maps holds an image, so there is nothing to decode".to_owned());
    }
    lines
}

/// Whether a stage has pictures anywhere: an image entry in its archive, or an image file in its loose folder.
pub fn has_pictures(maps: &Path, stage: &str) -> bool {
    if let Some(archive) = archive_for(maps, stage) {
        if let Ok(zip) = rbr_formats::rbz::open(&archive) {
            if zip.file_names().filter_map(|name| name.ok()).any(|name| is_image(&name)) {
                return true;
            }
        }
    }
    let Some(folder) = find(maps, &format!("{stage}_textures")) else { return false };
    let Ok(entries) = std::fs::read_dir(&folder) else { return false };
    let mut stack: Vec<std::path::PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            stack.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|entry| entry.path()));
        } else if path.file_name().and_then(|name| name.to_str()).is_some_and(is_image) {
            return true;
        }
    }
    false
}

/// Where the stage's archive is: the first of `maps` that holds `{stage}_textures.rbz`, ignoring case.
pub fn archive_for(maps: &Path, stage: &str) -> Option<PathBuf> {
    let wanted = format!("{stage}_textures.rbz").to_ascii_lowercase();
    std::fs::read_dir(maps).ok()?.flatten().map(|entry| entry.path()).find(|path| {
        path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.to_ascii_lowercase() == wanted)
    })
}

/// Loads the textures of the materials `ids` name: the archive entry, the DDS decode, the downscale, the mips.
///
/// Every failure is a line in [`Loaded::skipped`] and a `None` for that material, never an error for the stage.
pub fn load(maps: &Path, stage: &str, sections: &[rbr_formats::ini::Section], ids: &[u32]) -> Loaded {
    let mut loaded = Loaded::default();
    let names = texture_names(sections);
    // The archive is optional: an install that was extracted from the game's cabinets (RallySimFans and the packs built
    // from it) keeps every picture as a loose file in `<stage>_textures/`, with no `.rbz` beside it. Giving up here was
    // the reason a stage's four materials all reported "0 of 4 textures" on a phone whose Maps folder is folders.
    let archive = archive_for(maps, stage);
    let mut zip = match &archive {
        Some(path) => match rbr_formats::rbz::open(path) {
            Ok(zip) => Some(zip),
            Err(e) => {
                loaded.skipped.push(format!("{}: {e}", path.display()));
                None
            }
        },
        None => None,
    };
    // The archive's names as stored, and the same names reduced for comparison: an entry is found by its normalised name,
    // so a case or a separator that differs from what the desktop writes cannot hide a texture.
    let mut index: HashMap<String, String> = HashMap::new();
    if let Some(zip) = &mut zip {
        let stored: Vec<String> = zip.file_names().filter_map(|name| name.ok()).map(|name| name.into_owned()).collect();
        for entry in &stored {
            index.entry(normal(entry)).or_insert_with(|| entry.clone());
        }
        loaded.entries = stored.iter().take(40).cloned().collect();
    }
    // Every picture in the stage's folder, by stem: the weather and wear subfolders are whatever the install has.
    let folder = loose_index(maps, stage);
    if !folder.is_empty() {
        loaded.folder = folder.len();
    }
    let mut textures = HashMap::new();
    for &id in ids {
        if textures.contains_key(&id) {
            continue;
        }
        let Some(name) = names.get(&id) else {
            loaded.skipped.push(format!("texture {id}: no TextureInfo entry"));
            continue;
        };
        let wanted = candidates(stage, name);
        if loaded.asked.is_empty() {
            loaded.asked = wanted.iter().take(6).cloned().collect();
        }
        // The archive first, then the loose folder the retail stages and every extracted install use.
        let found = wanted.iter().find_map(|candidate| index.get(&normal(candidate)).cloned());
        let (bytes, where_from) = match found {
            Some(entry) if zip.is_some() => {
                let Ok(mut file) = rbr_formats::rbz::by_name(zip.as_mut().expect("checked above"), &entry) else {
                    loaded.skipped.push(format!("texture {id} ({name}): {entry} could not be read"));
                    continue;
                };
                let mut bytes = Vec::new();
                if std::io::Read::read_to_end(&mut file, &mut bytes).is_err() {
                    loaded.skipped.push(format!("texture {id} ({name}): {entry} could not be read to its end"));
                    continue;
                }
                (bytes, entry)
            }
            _ => {
                // The folder the install has, by the material's stem, whatever subfolders it keeps it in; the listed
                // candidates come second, for a layout whose folders are not under the stage's own folder.
                let by_stem = rbr_formats::stage_textures::stem(name).to_ascii_lowercase();
                let found = folder
                    .get(&by_stem)
                    .cloned()
                    .or_else(|| wanted.iter().find_map(|candidate| loose(maps, candidate)));
                let Some(path) = found else {
                    loaded.skipped.push(format!(
                        "texture {id} ({name}): {} and no {by_stem} among {} files of the folder, nor among {} paths \
                         tried, e.g. {}",
                        match &archive {
                            Some(path) => format!("no entry in {}", path.display()),
                            None => format!("no {stage}_textures.rbz in {}", maps.display()),
                        },
                        folder.len(),
                        wanted.len(),
                        wanted[0]
                    ));
                    continue;
                };
                match std::fs::read(&path) {
                    Ok(bytes) => (bytes, path.display().to_string()),
                    Err(e) => {
                        loaded.skipped.push(format!("texture {id} ({name}): {}: {e}", path.display()));
                        continue;
                    }
                }
            }
        };
        loaded.matched.push(where_from.clone());
        match decode(&bytes) {
            Ok((width, height, pixels)) => {
                let (width, height, pixels) = downscale(width, height, pixels);
                textures.insert(id, Texture { width, height, levels: mips(width, height, pixels) });
            }
            Err(e) => loaded.skipped.push(format!("texture {id} ({where_from}): {e}")),
        }
    }
    let mut skipped = loaded.skipped;
    let textures = fit_budget(textures, &mut skipped);
    loaded.bytes = textures.values().map(Texture::bytes).sum();
    loaded.loaded = textures.len();
    loaded.skipped = skipped;
    loaded.textures = textures;
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DXT1 4×4 block: two colours and no transparency, all texels the same mid grey.
    fn dxt1_grey(value: u8) -> Vec<u8> {
        // The same value in all three channels of RGB565: 5 bits red, 6 green, 5 blue.
        let five = (u16::from(value) * 31 / 255) << 11;
        let six = (u16::from(value) * 63 / 255) << 5;
        let colour = five | six | (u16::from(value) * 31 / 255);
        let mut block = Vec::new();
        block.extend_from_slice(&colour.to_le_bytes());
        block.extend_from_slice(&0u16.to_le_bytes());
        block.extend_from_slice(&0u32.to_le_bytes());
        block
    }

    fn dds_dxt1(width: u32, height: u32, texels: &[u8]) -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(b"DDS ");
        let mut header = vec![0u8; 124];
        header[0..4].copy_from_slice(&124u32.to_le_bytes());
        header[8..12].copy_from_slice(&height.to_le_bytes());
        header[12..16].copy_from_slice(&width.to_le_bytes());
        // Pixel format: 32 bytes at offset 72 of the header, FourCC DXT1.
        header[72..76].copy_from_slice(&32u32.to_le_bytes());
        header[76..80].copy_from_slice(&4u32.to_le_bytes());
        header[80..84].copy_from_slice(b"DXT1");
        file.extend_from_slice(&header);
        file.extend_from_slice(texels);
        file
    }

    /// An install extracted from the cabinets: the stage's pictures are loose files in `<stage>_textures/dry/`, and
    /// there is no `.rbz` beside them. Before this was fixed, `load` returned at the missing archive with "0 of 4".
    #[test]
    fn a_stage_without_an_archive_reads_its_loose_folder() {
        let root = std::env::temp_dir().join(format!("rbr-android-loose-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let maps = root.join("Maps");
        let folder = maps.join("track-9_O_textures").join("dry");
        std::fs::create_dir_all(&folder).expect("the Maps folder");
        std::fs::write(folder.join("ROAD01.dds"), dds_dxt1(4, 4, &dxt1_grey(128))).expect("the picture");

        let sections = rbr_formats::ini::parse("[TextureInfo]\nTexture0 = ROAD01\n").expect("the ini");
        let loaded = load(&maps, "track-9_O", &sections, &[0]);
        assert_eq!(loaded.loaded, 1, "{}", loaded.report());
        assert!(loaded.textures.contains_key(&0), "{}", loaded.report());
        assert!(loaded.matched[0].ends_with("ROAD01.dds"), "{:?}", loaded.matched);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_stage_ini_is_named_with_and_without_its_weather_letter() {
        assert_eq!(ini_names("track-10_O"), vec!["track-10_O.ini", "track-10.ini"]);
        assert_eq!(ini_names("track-4"), vec!["track-4.ini"]);
    }

    /// The folder report names what is in the folder: the subfolder the loader asks for, and the files inside it.
    #[test]
    fn the_folder_report_names_the_subfolders_and_their_files() {
        let root = std::env::temp_dir().join(format!("rbr-android-detail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let maps = root.join("Maps");
        let dry = maps.join("TRACK-9_O_Textures").join("dry");
        std::fs::create_dir_all(&dry).expect("the folder");
        std::fs::write(dry.join("ROAD01.dds"), vec![0u8; 2048]).expect("a picture");
        std::fs::write(dry.join("GRASS01.dds"), vec![0u8; 1024]).expect("a picture");

        // The stage's key is lower case in the folder name, and the lookup does not care about the case.
        let lines = folder_detail(&maps, "track-9_O");
        let all = lines.join("\n");
        assert!(all.contains("1 subfolders (dry)"), "{all}");
        assert!(all.contains("2 files, first"), "{all}");
        assert!(all.contains("GRASS01.dds (1 KiB)"), "{all}");
        assert!(all.contains("ROAD01.dds (2 KiB)"), "{all}");
        assert_eq!(count_files(&maps.join("TRACK-9_O_Textures")), 2);
        std::fs::remove_dir_all(&root).ok();
    }

    /// The wear folders are whatever the install ships: a picture in `wet/normal` is found, though no list of
    /// candidates names that pair, and it is found before the listed paths are tried.
    #[test]
    fn the_folder_walk_finds_a_picture_in_any_subfolder() {
        let root = std::env::temp_dir().join(format!("rbr-android-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let maps = root.join("Maps");
        let wear = maps.join("track-9_O_textures").join("wet").join("normal");
        std::fs::create_dir_all(&wear).expect("the folder");
        std::fs::write(wear.join("Road01.dds"), dds_dxt1(4, 4, &dxt1_grey(128))).expect("a picture");

        let index = loose_index(&maps, "track-9_O");
        assert_eq!(index.len(), 1, "{index:?}");
        assert!(index.contains_key("road01"), "the stem is matched ignoring case: {index:?}");

        let sections = rbr_formats::ini::parse("[TextureInfo]\nTexture0 = ROAD01\n").expect("the ini");
        let loaded = load(&maps, "track-9_O", &sections, &[0]);
        assert_eq!(loaded.loaded, 1, "{}", loaded.report());
        assert_eq!(loaded.folder, 1, "one picture in the folder");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_dxt1_file_decodes_to_its_texels() {
        let file = dds_dxt1(4, 4, &dxt1_grey(128));
        let (width, height, pixels) = decode(&file).expect("a 4x4 DXT1 file");
        assert_eq!((width, height), (4, 4));
        assert_eq!(pixels.len(), 4 * 4 * 4);
        // RGB565 quantises: 128 lands within a step of itself, and the block is opaque.
        assert!(pixels[0..3].iter().all(|channel| (123..=133).contains(channel)), "{:?}", &pixels[0..4]);
        assert_eq!(pixels[3], 255, "the block's alpha");
    }

    #[test]
    fn a_file_that_is_not_a_dds_says_so() {
        assert!(decode(b"not a dds").is_err());
    }

    #[test]
    fn the_mip_chain_halves_to_one_texel() {
        let pixels = vec![200u8; 8 * 8 * 4];
        let levels = mips(8, 8, pixels);
        assert_eq!(levels.len(), 4, "8, 4, 2, 1");
        assert_eq!(levels[0].len(), 8 * 8 * 4);
        assert_eq!(levels[3].len(), 4);
        assert_eq!(levels[2][0], 200, "an even image keeps its value");
    }

    #[test]
    fn a_texture_over_the_side_limit_is_halved_until_it_fits() {
        let side = MAX_SIDE + 1;
        let pixels = vec![0u8; side as usize * 4 * 4];
        let (width, height, _) = downscale(side, 4, pixels);
        assert!(width <= MAX_SIDE && height >= 1, "{width}x{height}");
    }

    #[test]
    fn the_budget_halves_the_largest_until_it_fits() {
        // One texture that cannot fit the budget at 4096², and a small one that can.
        // 8192² is 256 MiB, twice the budget: it has to come down to 4096² (64 MiB) to fit.
        let big = Texture { width: 8192, height: 8192, levels: vec![vec![1u8; 8192 * 8192 * 4]] };
        let small = Texture { width: 4, height: 4, levels: vec![vec![2u8; 4 * 4 * 4]] };
        let mut textures = HashMap::new();
        textures.insert(1, big);
        textures.insert(2, small);
        let mut skipped = Vec::new();
        let fitted = fit_budget(textures, &mut skipped);
        let bytes: usize = fitted.values().map(Texture::bytes).sum();
        assert!(bytes <= BUDGET, "{bytes} over the budget");
        assert!(fitted.contains_key(&2), "the small one is untouched");
        assert_eq!(fitted.get(&1).map(Texture::side), Some(4096), "the big one was halved once");
        assert!(skipped.is_empty(), "halving was enough: {skipped:?}");
    }

    /// A stored (uncompressed) ZIP holding `entries`, which are written exactly as given.
    fn zip_with(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let crc32 = |bytes: &[u8]| {
            let mut crc = 0xffff_ffffu32;
            for byte in bytes {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
                }
            }
            !crc
        };
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in entries {
            let offset = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc32(data).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&[0u8; 4]);
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc32(data).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0u8; 12]);
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let directory = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&directory.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    /// A 4×4 DXT1 file, one mid-grey block.
    fn dxt1_file() -> Vec<u8> {
        dds_dxt1(4, 4, &dxt1_grey(128))
    }

    #[test]
    fn an_entry_stored_in_another_case_with_backslashes_is_found() {
        // The archive as RallySimFans rewrites it: upper case, backslashes, no wear folder.
        let archive = zip_with(&[("TRACK-4_E_TEXTURES\\DRY\\Road01.DDS", dxt1_file())]);
        let maps = std::env::temp_dir().join(format!("rbr-mixed-{}", std::process::id()));
        std::fs::create_dir_all(&maps).expect("a folder");
        std::fs::write(maps.join("track-4_E_textures.rbz"), &archive).expect("an archive");
        let section = rbr_formats::ini::Section {
            name: "TextureInfo".to_owned(),
            entries: vec![("Texture1".to_owned(), "ROAD01.tga".to_owned())],
        };
        let loaded = load(&maps, "track-4_E", &[section], &[1]);
        assert_eq!(loaded.loaded, 1, "{}", loaded.report());
        assert_eq!(loaded.matched, vec!["TRACK-4_E_TEXTURES\\DRY\\Road01.DDS".to_owned()]);
        assert!(loaded.textures.get(&1).is_some_and(|texture| texture.width == 4));
        std::fs::remove_dir_all(&maps).ok();
    }

    #[test]
    fn the_survey_counts_images_and_proves_the_loader_on_an_archive_that_has_them() {
        let maps = std::env::temp_dir().join(format!("rbr-survey-{}", std::process::id()));
        std::fs::create_dir_all(&maps).expect("a folder");
        let full = zip_with(&[
            ("dry/ROAD01.dds", dxt1_file()),
            ("dry/GRASS01.dds", dxt1_file()),
            ("shadow_0.dat", vec![0u8; 4]),
        ]);
        std::fs::write(maps.join("track-7_textures.rbz"), &full).expect("an archive");
        let empty = zip_with(&[("dry/", Vec::new()), ("shadow_0.dat", vec![0u8; 4])]);
        std::fs::write(maps.join("track-4_E_textures.rbz"), &empty).expect("an archive");
        let lines = survey(&maps, &maps).join("\n");
        assert!(lines.contains("2 stage archives in Maps, 1 hold images, 1 hold none"), "{lines}");
        assert!(lines.contains("track-4_E_textures.rbz holds 2 entries, 0 images"), "{lines}");
        assert!(lines.contains("an outlier: other stages do hold images"), "{lines}");
        assert!(lines.contains("track-7_textures.rbz — 3 entries, 2 images"), "{lines}");
        assert!(lines.contains("decoded 4x4"), "the loader is proven on the archive that has pictures: {lines}");
        std::fs::remove_dir_all(&maps).ok();
    }

    #[test]
    fn a_loose_folder_is_read_when_the_archive_holds_no_picture() {
        // The retail layout, as this install has it: the `_textures.rbz` carries the folder names and the shadow, and the
        // pictures are loose files beside it.
        let maps = std::env::temp_dir().join(format!("rbr-loose-{}", std::process::id()));
        let folder = maps.join("TRACK-4_E_Textures").join("DRY");
        std::fs::create_dir_all(&folder).expect("the loose folder");
        std::fs::write(folder.join("Road01.DDS"), dxt1_file()).expect("a loose texture");
        let archive = zip_with(&[("dry/", Vec::new()), ("shadow_0.dat", vec![0u8; 4])]);
        std::fs::write(maps.join("track-4_E_textures.rbz"), &archive).expect("the archive");
        let section = rbr_formats::ini::Section {
            name: "TextureInfo".to_owned(),
            entries: vec![("Texture1".to_owned(), "ROAD01.tga".to_owned())],
        };
        let loaded = load(&maps, "track-4_E", &[section], &[1]);
        assert_eq!(loaded.loaded, 1, "{}", loaded.report());
        assert_eq!(loaded.matched.len(), 1);
        assert!(loaded.matched[0].ends_with("Road01.DDS"), "{}", loaded.matched[0]);
        assert!(loaded.textures.get(&1).is_some_and(|texture| texture.width == 4));
        // The path is resolved through mixed case on every part.
        assert!(loose(&maps, "track-4_e_textures\\dry\\road01.dds").is_some());
        assert!(loose(&maps, "track-4_e_textures\\wet\\road01.dds").is_none(), "no wet folder here");
        std::fs::remove_dir_all(&maps).ok();
    }

    #[test]
    fn the_archive_is_found_whatever_its_case() {
        let maps = std::env::temp_dir().join(format!("rbr-rbz-{}", std::process::id()));
        std::fs::create_dir_all(&maps).expect("a folder");
        let path = maps.join("TRACK-4_E_TEXTURES.RBZ");
        std::fs::write(&path, b"not a zip").expect("a file");
        assert_eq!(archive_for(&maps, "track-4_E"), Some(path.clone()), "the case does not hide it");
        // A file that is there but not a zip is a skip with a reason, not a panic.
        let loaded = load(&maps, "track-4_E", &[], &[1]);
        assert_eq!(loaded.loaded, 0);
        assert!(loaded.report().contains("TRACK-4_E_TEXTURES.RBZ"), "{}", loaded.report());
        std::fs::remove_dir_all(&maps).ok();
    }

    /// No archive and no folder: nothing loads, and the report says both, because "not in Maps" alone sent the reader
    /// looking for a missing archive that an extracted install never has.
    #[test]
    fn a_missing_archive_is_reported_and_loads_nothing() {
        let install = std::env::temp_dir().join(format!("rbr-textures-{}", std::process::id()));
        std::fs::create_dir_all(&install).expect("a folder");
        let sections =
            rbr_formats::ini::parse("[TextureInfo]\nTexture1 = ROAD01\nTexture2 = GRASS\n").expect("the ini");
        let loaded = load(&install, "track-4_E", &sections, &[1, 2]);
        assert_eq!(loaded.loaded, 0);
        assert!(loaded.textures.is_empty());
        assert!(loaded.report().contains("no track-4_E_textures.rbz in"), "{}", loaded.report());
        assert!(loaded.report().contains("among 0 files of the folder"), "{}", loaded.report());
        std::fs::remove_dir_all(&install).ok();
    }
}
