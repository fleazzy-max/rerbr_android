//! The two questions the start screen (`dev.rerbr.android.Native`) asks the native side.
//!
//! The start screen is Java and runs before any window, GPU or event loop exists, so these are plain functions with
//! no state: the folder is checked, the answer is a string, and Java decides what to show.

use std::path::Path;

use crate::{content, game};

/// `Native.checkGame(folder)`: `ok` or `missing`, the detail, and the folder, one per line.
#[no_mangle]
pub extern "system" fn Java_dev_rerbr_android_Native_checkGame<'a>(
    mut env: jni::JNIEnv<'a>,
    _class: jni::objects::JClass,
    folder: jni::objects::JString<'a>,
) -> jni::sys::jstring {
    let folder: String = env.get_string(&folder).map(Into::into).unwrap_or_default();
    let base = Path::new(folder.trim());
    // Mods live beside the install, never inside it: a broken mod cannot damage what was installed.
    let mods = base.parent().map(|parent| parent.join("rbr-mods")).unwrap_or_else(|| base.join("rbr-mods"));
    let content = content::Content::discover(base, &mods, content::Limits::default());
    let report = game::check(base);
    let lists = game::lists(base).ok();
    let mut answer = game::summary(&report, lists.as_ref());
    answer.push_str(&content.line());
    match env.new_string(answer) {
        Ok(text) => text.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// `Native.version()`: the version the app was built as, for the start screen's title.
#[no_mangle]
pub extern "system" fn Java_dev_rerbr_android_Native_version<'a>(
    env: jni::JNIEnv<'a>,
    _class: jni::objects::JClass,
) -> jni::sys::jstring {
    match env.new_string(env!("CARGO_PKG_VERSION")) {
        Ok(text) => text.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
