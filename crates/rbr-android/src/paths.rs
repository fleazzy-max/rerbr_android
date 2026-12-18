//! Where the app puts the file a crash leaves, so that a phone can hand it on.
//!
//! Two folders, both written: the app's own (`files/logs`), which always works but which Android 11 and later hide
//! from every other app and from file managers, and `Android/media/<package>/logs`, which sits beside the hidden
//! one, needs no permission, and shows up in a file manager or over USB.

use std::path::{Path, PathBuf};

/// The folder a file manager can reach, derived from the app's external files folder.
///
/// `external_files` is `Android/data/<package>/files`, as `AndroidApp::external_data_path` reports it. The result is
/// `Android/media/<package>`: `None` when the path is not shaped that way, which is the only safe answer when the
/// caller has to guess.
pub fn shared_media_dir(external_files: &Path) -> Option<PathBuf> {
    let package = external_files.parent()?;
    let data = package.parent()?;
    let android = data.parent()?;
    if package.file_name()?.is_empty() || data.file_name()? != "data" || android.file_name()? != "Android" {
        return None;
    }
    Some(android.join("media").join(package.file_name()?))
}

/// The folder the installer puts the game in: `Android/media/<package>/rbr`. Read from, never moved by the app.
pub fn game_dir(external_files: &Path) -> Option<PathBuf> {
    Some(shared_media_dir(external_files)?.join("rbr"))
}

/// The shared `settings.txt`: beside the game folder, in the media folder itself.
///
/// It is **not** derived from the log folder. Deriving it from there is what put the settings inside `rbr/` and then
/// made the game look in `rbr/rbr`: one folder changed and two others moved with it.
pub fn settings_file(external_files: &Path) -> Option<PathBuf> {
    Some(shared_media_dir(external_files)?.join("settings.txt"))
}

/// The logs: inside the game folder, in `logs`, so a file manager can open them and a reinstall keeps them.
pub fn log_dir(external_files: &Path) -> Option<PathBuf> {
    Some(game_dir(external_files)?.join("logs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_media_folder_beside_the_hidden_one() {
        let external = Path::new("/storage/emulated/0/Android/data/dev.rerbr.android/files");
        assert_eq!(
            shared_media_dir(external),
            Some(PathBuf::from("/storage/emulated/0/Android/media/dev.rerbr.android"))
        );
    }

    #[test]
    fn follows_a_secondary_volume() {
        let external = Path::new("/storage/1A2B-3C4D/Android/data/dev.rerbr.android/files");
        assert_eq!(
            shared_media_dir(external),
            Some(PathBuf::from("/storage/1A2B-3C4D/Android/media/dev.rerbr.android"))
        );
    }

    #[test]
    fn the_logs_go_in_the_rbr_folder_a_file_manager_can_open() {
        let external = Path::new("/storage/emulated/0/Android/data/dev.rerbr.android/files");
        assert_eq!(
            log_dir(external),
            Some(PathBuf::from("/storage/emulated/0/Android/media/dev.rerbr.android/rbr/logs"))
        );
        assert_eq!(log_dir(Path::new("/data/local/tmp")), None);
    }

    #[test]
    fn the_three_folders_are_where_they_say_and_the_logs_cannot_move_the_game() {
        let external = Path::new("/storage/emulated/0/Android/data/dev.rerbr.android/files");
        let game = game_dir(external).expect("the game folder");
        assert_eq!(game, PathBuf::from("/storage/emulated/0/Android/media/dev.rerbr.android/rbr"));
        assert_eq!(
            log_dir(external),
            Some(PathBuf::from("/storage/emulated/0/Android/media/dev.rerbr.android/rbr/logs"))
        );
        assert_eq!(
            settings_file(external),
            Some(PathBuf::from("/storage/emulated/0/Android/media/dev.rerbr.android/settings.txt"))
        );
        // The settings belong beside the game folder, never inside it: inside is what produced `rbr/rbr`.
        assert_eq!(settings_file(external).expect("settings").parent(), game.parent());
        // The logs are the only thing inside the game folder, and nothing may put the game inside the logs.
        assert_eq!(log_dir(external).expect("logs").parent(), Some(game.as_path()));
        assert_ne!(log_dir(external).expect("logs"), Some(game));
    }

    #[test]
    fn refuses_a_path_that_is_not_an_app_folder() {
        assert_eq!(shared_media_dir(Path::new("/data/local/tmp")), None);
        assert_eq!(shared_media_dir(Path::new("/")), None);
        assert_eq!(shared_media_dir(Path::new("/storage/emulated/0/Android/data/files")), None);
    }
}
