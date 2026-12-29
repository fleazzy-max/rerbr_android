//! The one place content comes from: the installed game first, then any mods on top of it.
//!
//! Nothing outside this module builds a path into the game's files. A car, a stage, a physics archive or a texture is
//! asked for by its path inside the content (`Cars/Cars.ini`, `Maps/track-54/…`) and found through [`Content::find`],
//! so a mod folder can override a base file without any code knowing that mods exist.
//!
//! Two rules are the whole design:
//!
//! * **Mods are separate.** They live in their own folder under the app's media directory, never inside the installed
//!   game, so a broken mod cannot damage the install. Removing the folder removes the mod.
//! * **The same limits apply to everything.** [`Limits`] is carried with the content, so a mod cannot ask for a texture
//!   the phone's GPU cannot take, or for more memory than the app was given.
//!
//! This is the layer, not the feature: there is no mod installer, no enable/disable switch and no mod browser yet
//! (`MODS.md`).

use std::path::{Path, PathBuf};

use crate::game;

/// What the phone can be asked to hold. Applied to the base game and to every mod alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest texture on a side the GPU takes. The A04e's adapter says 4096, and a texture past it is a hard
    /// failure in wgpu, so content is checked against this rather than discovered by crashing.
    pub max_texture: u32,
    /// The most texture memory all content may ask for, in bytes.
    pub max_texture_memory: u64,
    /// The most files one root may hold, as a guard against a folder of junk.
    pub max_files: u32,
}

impl Default for Limits {
    /// The A04e's own numbers, which is the phone this port is built against.
    fn default() -> Self {
        Self { max_texture: 4096, max_texture_memory: 512 << 20, max_files: 200_000 }
    }
}

impl Limits {
    /// The limits for an adapter that reports its own largest texture: never more than the default, never less than
    /// the adapter allows.
    pub fn for_adapter(max_texture: u32) -> Self {
        Self { max_texture: max_texture.min(Self::default().max_texture), ..Self::default() }
    }
}

/// One folder content is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// `rbr` for the installed game, the folder's own name for a mod.
    pub name: String,
    pub path: PathBuf,
    /// Whether this is a mod, and so may be removed without touching the install.
    pub is_mod: bool,
}

impl Root {
    /// The file `relative` in this root, matching the parts' case: a folder copied from Windows keeps its own.
    pub fn find(&self, relative: &str) -> Option<PathBuf> {
        game::resolve(&self.path, relative)
    }
}

/// Where content is read from, in order: the installed game, then each mod over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    roots: Vec<Root>,
    limits: Limits,
}

impl Content {
    /// The install at `base`, then every folder inside `mods` that holds content.
    ///
    /// A mod folder that does not exist, cannot be read, or holds nothing recognisable is skipped rather than being an
    /// error: a mod is optional by definition. The install is not: `check` reports what it is missing.
    pub fn discover(base: &Path, mods: &Path, limits: Limits) -> Self {
        let mut roots = vec![Root { name: "rbr".to_owned(), path: base.to_path_buf(), is_mod: false }];
        if let Ok(entries) = std::fs::read_dir(mods) {
            let mut found: Vec<Root> = entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().is_dir())
                .filter(|entry| holds_content(&entry.path()))
                .map(|entry| Root {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    path: entry.path(),
                    is_mod: true,
                })
                .collect();
            found.sort_by(|a, b| a.name.cmp(&b.name));
            roots.extend(found);
        }
        Self { roots, limits }
    }

    /// The installed game, which is always the first root.
    pub fn base(&self) -> &Root {
        &self.roots[0]
    }

    /// The mods found, in name order.
    pub fn mods(&self) -> impl Iterator<Item = &Root> {
        self.roots.iter().filter(|root| root.is_mod)
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// The file `relative`, from the last root that has it: a mod overrides the base, which is what a mod is for.
    pub fn find(&self, relative: &str) -> Option<PathBuf> {
        self.roots.iter().rev().find_map(|root| root.find(relative))
    }

    /// One line for the log and the status line: what is installed and how many mods sit over it.
    pub fn line(&self) -> String {
        let mods: Vec<&str> = self.mods().map(|root| root.name.as_str()).collect();
        if mods.is_empty() {
            format!(
                "base only · limits: texture {} px, {} MB",
                self.limits.max_texture,
                self.limits.max_texture_memory >> 20
            )
        } else {
            format!(
                "base + {} mod(s): {} · limits: texture {} px",
                mods.len(),
                mods.join(", "),
                self.limits.max_texture
            )
        }
    }
}

/// Whether a folder is a mod with content this port understands: a car list, a stage list, or a physics archive.
///
/// A folder of screenshots is not a mod, and is skipped rather than reported as a broken one.
fn holds_content(folder: &Path) -> bool {
    ["Cars/Cars.ini", "Maps/Tracks.ini", "physics.rbz"].iter().any(|file| game::resolve(folder, file).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rbr-content-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("scratch");
        path
    }

    fn write(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("file");
    }

    #[test]
    fn the_install_is_the_first_root_and_mods_follow_it() {
        let base = scratch("base");
        let mods = scratch("mods");
        write(&base, "Cars/Cars.ini", "[Car01]\n");
        write(&mods.join("alpha"), "Maps/Tracks.ini", "[Map54]\n");
        write(&mods.join("zeta"), "physics.rbz", "not really");
        std::fs::create_dir_all(mods.join("screenshots")).expect("folder");

        let limits = Limits { max_texture: 2048, ..Limits::default() };
        let content = Content::discover(&base, &mods, limits);
        assert_eq!(content.limits(), limits, "the limits travel with the content");
        assert_eq!(content.base().name, "rbr");
        assert!(!content.base().is_mod);
        let names: Vec<&str> = content.mods().map(|root| root.name.as_str()).collect();
        assert_eq!(names, ["alpha", "zeta"], "in name order, and the folder without content is skipped");
    }

    #[test]
    fn a_mod_file_overrides_the_installs() {
        let base = scratch("override-base");
        let mods = scratch("override-mods");
        write(&base, "Cars/Cars.ini", "base");
        write(&mods.join("pack"), "Cars/Cars.ini", "mod");

        let content = Content::discover(&base, &mods, Limits::default());
        let found = content.find("Cars/Cars.ini").expect("found");
        assert_eq!(std::fs::read_to_string(found).expect("read"), "mod");
        assert_eq!(content.find("Cars/Nothing.ini"), None, "a missing file is None, not an error");
    }

    #[test]
    fn the_case_of_a_windows_copy_does_not_matter() {
        let base = scratch("case");
        let mods = scratch("case-mods");
        write(&base, "CARS/CARS.INI", "base");
        let content = Content::discover(&base, &mods, Limits::default());
        assert!(content.find("Cars/Cars.ini").is_some());
    }

    #[test]
    fn a_phone_without_mods_still_reads_the_install() {
        let base = scratch("no-mods");
        let missing = base.join("does-not-exist");
        let content = Content::discover(&base, &missing, Limits::default());
        assert_eq!(content.mods().count(), 0);
        assert!(content.line().starts_with("base only"), "{}", content.line());
    }

    #[test]
    fn the_limits_never_exceed_the_default_and_follow_a_smaller_adapter() {
        assert_eq!(Limits::for_adapter(8192).max_texture, 4096, "a phone is not asked for more than 4096");
        assert_eq!(Limits::for_adapter(2048).max_texture, 2048, "and a smaller GPU caps it lower");
    }
}
