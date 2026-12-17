//! The two questions the start screen (`dev.rerbr.android.Native`) asks the native side.
//!
//! The start screen is Java and runs before any window, GPU or event loop exists, so these are plain functions with
//! no state: the folder is checked, the answer is a string, and Java decides what to show.

use std::path::Path;

use crate::game;

/// `Native.checkGame(folder)`: `ok` or `missing`, the detail, and the folder, one per line.
#[no_mangle]
pub extern "system" fn Java_dev_rerbr_android_Native_checkGame<'a>(
    mut env: jni::JNIEnv<'a>,
    _class: jni::objects::JClass,
    folder: jni::objects::JString<'a>,
) -> jni::sys::jstring {
    let folder: String = env.get_string(&folder).map(Into::into).unwrap_or_default();
    let folder = Path::new(folder.trim());
    let report = game::check(folder);
    let lists = game::lists(folder).ok();
    let answer = game::summary(&report, lists.as_ref());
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
