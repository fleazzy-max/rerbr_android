//! Reads the game's files on a thread of its own.
//!
//! The stage parse took 1625 ms and the texture read 4227 ms on the A04e, both on the render thread, which froze the
//! screen for six seconds before the stage appeared. The reads happen here; the uploads stay on the render thread,
//! because a `wgpu::Device` belongs to the thread that made it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// The stage, parsed, with everything the render thread needs to log it.
pub struct Stage {
    pub install: PathBuf,
    pub lists: crate::game::Lists,
    pub winner: Option<(String, crate::stage::Loaded)>,
    pub textured: bool,
    pub reports: Vec<String>,
    pub lists_ms: u128,
    pub parse_ms: u128,
    pub tried: usize,
    /// The stage's surface under the car, built here so the render thread never pays for it.
    pub terrain: Option<crate::terrain::Field>,
}

/// The stage's pictures, read and ready to upload.
pub struct Textures {
    pub install: PathBuf,
    pub key: String,
    pub loaded: crate::textures::Loaded,
    pub materials: usize,
    pub ms: u128,
}

/// The car, read from the install and placed at the stage's start.
pub struct Car {
    pub name: String,
    pub loaded: crate::car::Loaded,
    pub ms: u128,
}

pub enum Ready {
    Stage(Box<Stage>),
    Car(Box<Car>),
    Textures(Box<Textures>),
    Failed(String),
}

/// Starts the reads. The receiver is drained by [`crate::app`] once a frame; nothing here touches the GPU.
pub fn spawn(install: PathBuf, setting: Option<String>, survey: bool) -> Receiver<Ready> {
    let (send, receive) = channel();
    let name = "rbr-loader".to_owned();
    if let Err(e) = std::thread::Builder::new().name(name).spawn(move || run(install, setting, survey, &send)) {
        crate::logging::error(&format!("loading: the loader thread could not be started: {e}"));
    }
    receive
}

fn run(install: PathBuf, setting: Option<String>, survey: bool, send: &Sender<Ready>) {
    let lists_started = Instant::now();
    let lists = match crate::game::lists(&install) {
        Ok(lists) => lists,
        Err(e) => {
            let _ = send.send(Ready::Failed(format!("game lists: {e}")));
            return;
        }
    };
    let lists_ms = lists_started.elapsed().as_millis();
    let ids = crate::stage::order_ids(&lists.stage_ids, setting.as_deref());
    let parsing = Instant::now();
    let (winner, textured, reports) = crate::stage::prefer_textured(&install, &ids, 8);
    let parse_ms = parsing.elapsed().as_millis();
    if let Some((id, loaded)) = &winner {
        let from = loaded.start.or_else(|| loaded.geometry.bounds.map(|bounds| bounds.centre())).unwrap_or([0.0; 3]);
        if let Some([half, ninety, ninetynine, farthest]) = crate::stage::reach(&loaded.geometry.positions, from) {
            crate::logging::info(&format!(
                "stage reach: {id} from ({:.0}, {:.0}, {:.0}): half the vertices within {half:.0} m, 90% within \
                 {ninety:.0} m, 99% within {ninetynine:.0} m, farthest {farthest:.0} m",
                from[0], from[1], from[2]
            ));
        }
    }
    let terrain = winner.as_ref().and_then(|(id, loaded)| {
        let started = Instant::now();
        let field = crate::terrain::Field::build(&loaded.geometry);
        if let Some(field) = &field {
            let (cols, rows, cell) = field.grid();
            crate::logging::info(&format!(
                "terrain: {id} {} triangles in {cols}x{rows} cells of {cell:.0} m, {} ms off the render thread",
                loaded.geometry.triangles(),
                started.elapsed().as_millis()
            ));
        }
        field
    });
    let materials = winner.as_ref().map(|(_, loaded)| loaded.geometry.materials.clone()).unwrap_or_default();
    let key = winner.as_ref().map(|(_, loaded)| loaded.summary.file.clone());
    let stage = Stage {
        install: install.clone(),
        lists,
        winner,
        textured,
        reports,
        lists_ms,
        parse_ms,
        tried: ids.len(),
        terrain,
    };
    let car_name = stage.lists.first_car.clone();
    if send.send(Ready::Stage(Box::new(stage))).is_err() {
        return;
    }
    // The car is read after the stage is on its way, so the stage is never behind the model: a car that fails costs
    // its own line in the log and nothing else.
    if let Some(name) = car_name {
        let started = Instant::now();
        match crate::car::probe(&install, &name) {
            Ok(loaded) => {
                let car = Car { name: name.clone(), loaded, ms: started.elapsed().as_millis() };
                if send.send(Ready::Car(Box::new(car))).is_err() {
                    return;
                }
            }
            Err(e) => crate::logging::error(&format!("car: {e}")),
        }
    }
    let Some(key) = key else { return };
    let install = install.clone();
    let started = Instant::now();
    let loaded = stage_textures(Some(&install), Some(&key), &materials);
    if let Some(maps) = crate::stage::maps_dir(&install) {
        for line in stage_materials(&maps, &key, &materials, &loaded) {
            crate::logging::info(&format!("stage material: {line}"));
        }
    }
    let ms = started.elapsed().as_millis();
    let mut distinct = materials.clone();
    distinct.sort_unstable();
    distinct.dedup();
    let textures = Textures { install: install.clone(), key, loaded, materials: distinct.len(), ms };
    let _ = send.send(Ready::Textures(Box::new(textures)));
    if survey {
        let started = Instant::now();
        let maps = install.join("Maps");
        for line in crate::textures::describe(&maps) {
            crate::logging::info(&line);
        }
        for line in crate::textures::survey(&maps, &install) {
            crate::logging::info(&line);
        }
        crate::logging::info(&format!("survey: {} ms", started.elapsed().as_millis()));
    }
}

/// The stage's materials against the pictures they got: one line each, the ground first.
pub fn stage_materials(maps: &Path, key: &str, materials: &[u32], loaded: &crate::textures::Loaded) -> Vec<String> {
    let sections = stage_ini(maps, key);
    let names = crate::textures::texture_names(&sections);
    crate::stage::material_report(materials, &loaded.textures, &names)
}

pub fn stage_textures(install: Option<&Path>, key: Option<&str>, materials: &[u32]) -> crate::textures::Loaded {
    let (Some(install), Some(key)) = (install, key) else {
        crate::logging::info("textures: no stage key to look up, every material keeps its tint");
        return crate::textures::Loaded::default();
    };
    // `Maps`, not the install's root: the geometry was read from there, and the `.ini` and the archive sit beside it. The
    // folder is matched ignoring case, like the stage probe's index.
    let Some(maps) = crate::stage::maps_dir(install) else {
        crate::logging::info(&format!("textures: no Maps folder under {}", install.display()));
        return crate::textures::Loaded::default();
    };
    crate::logging::info(&format!("textures: looking in {}", maps.display()));
    for line in crate::textures::describe(&maps) {
        crate::logging::info(&line);
    }
    // The stage's own folder, in the shape it actually has: subfolders and the first files in each.
    for line in crate::textures::folder_detail(&maps, key) {
        crate::logging::info(&line);
    }
    let sections = stage_ini(&maps, key);
    let mut ids = materials.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let loaded = crate::textures::load(&maps, key, &sections, &ids);
    // Both halves of a name that does not match, side by side: the archive's own entries as stored, and the paths asked
    // for. Without them a "no entry" is a guess.
    crate::logging::info(&format!("textures: archive entries (up to 40): {}", loaded.entries.join(" | ")));
    crate::logging::info(&format!("textures: asked for, e.g.: {}", loaded.asked.join(" | ")));
    if !loaded.matched.is_empty() {
        crate::logging::info(&format!("textures: matched: {}", loaded.matched.join(" | ")));
    }
    crate::logging::info(&loaded.report());
    for line in &loaded.skipped {
        crate::logging::info(&format!("textures: {line}"));
    }
    loaded
}

/// The stage's `.ini`, by name ignoring case; no sections when it is not there or cannot be read.
fn stage_ini(maps: &std::path::Path, key: &str) -> Vec<rbr_formats::ini::Section> {
    // The stage's key carries its weather letter (`track-10_O`), and the retail `.ini` beside it does not
    // (`track-10.ini`): both names are tried, the key's first.
    let wanted = crate::textures::ini_names(key);
    let entries: Vec<std::path::PathBuf> =
        std::fs::read_dir(maps).ok().into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    let path = wanted.iter().find_map(|want| {
        entries.iter().find(|path| {
            path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.eq_ignore_ascii_case(want))
        })
    });
    let Some(path) = path else {
        crate::logging::info(&format!(
            "textures: neither {} is in {}, so no material can name a picture",
            wanted.join(" nor "),
            maps.display()
        ));
        return Vec::new();
    };
    crate::logging::info(&format!("textures: ini {}", path.display()));
    match std::fs::read(&path) {
        Ok(bytes) => match rbr_formats::ini::parse(&String::from_utf8_lossy(&bytes)) {
            Ok(sections) => sections,
            Err(e) => {
                crate::logging::info(&format!("textures: {}: {e:?}", path.display()));
                Vec::new()
            }
        },
        Err(e) => {
            crate::logging::info(&format!("textures: {}: {e}", path.display()));
            Vec::new()
        }
    }
}
