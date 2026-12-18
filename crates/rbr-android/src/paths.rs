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

/// The folder the logs are kept in: `Android/media/<package>/rbr/logs`, inside the app's media folder so a file
/// manager can open it and it needs no permission. It is beside the installed game, not inside it.
pub fn log_dir(external_files: &Path) -> Option<PathBuf> {
    Some(shared_media_dir(external_files)?.join("rbr").join("logs"))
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
    fn refuses_a_path_that_is_not_an_app_folder() {
        assert_eq!(shared_media_dir(Path::new("/data/local/tmp")), None);
        assert_eq!(shared_media_dir(Path::new("/")), None);
        assert_eq!(shared_media_dir(Path::new("/storage/emulated/0/Android/data/files")), None);
    }
}
