//! Saying a startup failure on the screen, because a phone user cannot read a log nobody told them about.
//!
//! The dialog is Java (`dev.rerbr.android.Errors`), not wgpu: a failure to make a device is exactly the case where
//! nothing can be drawn, so the message cannot depend on the GPU.

use android_activity::AndroidApp;

/// The Java class, and the signature both of its methods take.
const CLASS: &str = "dev/rerbr/android/Errors";
const SHOW: &str = "(Landroid/app/Activity;Ljava/lang/String;)V";

/// Shows `text` over the activity; its Close button finishes the activity, which ends the loop and the process.
///
/// Returns whether the call reached Java, so a caller with no other way to speak can close instead of hanging.
pub fn show(app: &AndroidApp, text: &str) -> bool {
    call(app, "show", text)
}

/// Shows `text` with a Choose folder button that opens the system's folder chooser; Close finishes the activity.
pub fn show_with_picker(app: &AndroidApp, text: &str) -> bool {
    call(app, "showWithPicker", text)
}

/// Shows `text` and blocks until Close is tapped: for a failure with no event loop left to keep the app alive.
pub fn show_and_wait(app: &AndroidApp, text: &str) -> bool {
    call(app, "showAndWait", text)
}

fn call(app: &AndroidApp, method: &str, text: &str) -> bool {
    // SAFETY: android-activity owns the VM and the activity for as long as `app` is alive, and the activity reference
    // is one it lent us: it is read here and never deleted.
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
        return false;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return false;
    };
    let activity = unsafe { jni::objects::JObject::from_raw(app.activity_as_ptr().cast()) };
    let Ok(text) = env.new_string(text) else {
        return false;
    };
    let text: jni::objects::JObject = text.into();
    let args = [jni::objects::JValue::Object(&activity), jni::objects::JValue::Object(&text)];
    env.call_static_method(CLASS, method, SHOW, &args).is_ok()
}

/// Sets the frame-rate and memory line over the surface (`dev.rerbr.android.Overlay`).
pub fn overlay(app: &AndroidApp, text: &str) -> bool {
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
        return false;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return false;
    };
    let activity = unsafe { jni::objects::JObject::from_raw(app.activity_as_ptr().cast()) };
    let Ok(text) = env.new_string(text) else {
        return false;
    };
    let text: jni::objects::JObject = text.into();
    let args = [jni::objects::JValue::Object(&activity), jni::objects::JValue::Object(&text)];
    env.call_static_method("dev/rerbr/android/Overlay", "show", SHOW, &args).is_ok()
}

/// The process's proportional set size in bytes (`Overlay.memory`); 0 when the phone does not say.
pub fn memory(app: &AndroidApp) -> u64 {
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
        return 0;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return 0;
    };
    match env.call_static_method("dev/rerbr/android/Overlay", "memory", "()J", &[]) {
        Ok(value) => value.j().unwrap_or(0).max(0) as u64,
        Err(_) => 0,
    }
}

/// The message the missing game files put on the screen: what is missing, the folder looked at, and the log.
pub fn game_message(missing: &str, folder: &std::path::Path, log: Option<&std::path::Path>) -> String {
    let mut text = format!(
        "Put the installed game (the folder holding Cars and Maps) on the phone, then tap Choose folder.\n\n\
         Looked in:\n{}\n\n{missing}\n\n\
         A folder outside the app's own needs All files access, which Choose folder asks for first.",
        folder.display()
    );
    if let Some(log) = log {
        text.push_str(&format!("\n\nThe log is at:\n{}", log.display()));
    }
    text
}

/// The message a failure puts on the screen: what failed, why, and where the log is.
pub fn message(what: &str, detail: &str, log: Option<&std::path::Path>) -> String {
    let mut text = format!("{what}.\n\n{detail}");
    if let Some(log) = log {
        text.push_str(&format!("\n\nThe log is at:\n{}", log.display()));
    }
    text
}
