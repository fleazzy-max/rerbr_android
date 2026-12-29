//! Saying a startup failure on the screen, because a phone user cannot read a log nobody told them about.
//!
//! The dialog is Java (`dev.rerbr.android.Errors`), not wgpu: a failure to make a device is exactly the case where
//! nothing can be drawn, so the message cannot depend on the GPU.

use android_activity::AndroidApp;

use crate::logging;

/// The Java class, and the signature both of its methods take.
///
/// The class is looked up through the activity's loader, never with `FindClass`: see [`class`].
const CLASS: &str = "dev/rerbr/android/Errors";
const SHOW: &str = "(Landroid/app/Activity;Ljava/lang/String;)V";
/// `Overlay.show` and `Overlay.status`: they answer whether the text got there, so a failure is not silent.
const OVERLAY: &str = "(Landroid/app/Activity;Ljava/lang/String;)Z";
/// The view that paints the touch controls, and its one method: the activity, the layout's fractions, and what the
/// thumbs are asking for.
const CONTROLS: &str = "dev/rerbr/android/Controls";
const CONTROLS_SHOW: &str = "(Landroid/app/Activity;[F[F)Z";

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

/// A class of the app, found through the activity's class loader.
///
/// `FindClass` on a thread the native side attached searches the **system** class loader, which cannot see the app's
/// own classes: that is the `FindClass` failure to fix here. The activity's loader can see them, and it works from any
/// thread.
fn class<'a>(
    env: &mut jni::JNIEnv<'a>,
    activity: &jni::objects::JObject<'a>,
    name: &str,
) -> Option<jni::objects::JClass<'a>> {
    let loader = env.call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[]).ok()?.l().ok()?;
    // A class the loader cannot find throws, and that exception would poison every later call on this thread.
    clear_exception(env, name);
    let name = env.new_string(name).ok()?;
    let found = env
        .call_method(&loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[(&name).into()])
        .ok()?
        .l()
        .ok()?;
    Some(jni::objects::JClass::from(found))
}

/// Clears a Java exception a failed call left pending, and says so in the log.
///
/// A pending exception makes every later JNI call on the thread fail, which is how one broken overlay call took the
/// frame-rate line down with it: the exception has to be cleared or the thread is poisoned for good.
fn clear_exception(env: &mut jni::JNIEnv, what: &str) {
    if env.exception_check().unwrap_or(false) {
        logging::error(&format!("jni: {what} threw; the exception is cleared so the next call can work"));
        if let Err(e) = env.exception_clear() {
            logging::error(&format!("jni: the exception could not be cleared: {e}"));
        }
    }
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
    let Some(class) = class(&mut env, &activity, CLASS) else {
        return false;
    };
    let Ok(text) = env.new_string(text) else {
        return false;
    };
    let text: jni::objects::JObject = text.into();
    let args = [jni::objects::JValue::Object(&activity), jni::objects::JValue::Object(&text)];
    env.call_static_method(&class, method, SHOW, &args).is_ok()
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
    let Some(class) = class(&mut env, &activity, "dev/rerbr/android/Overlay") else {
        return false;
    };
    let Ok(text) = env.new_string(text) else {
        return false;
    };
    let text: jni::objects::JObject = text.into();
    let args = [jni::objects::JValue::Object(&activity), jni::objects::JValue::Object(&text)];
    let shown = env.call_static_method(&class, "show", OVERLAY, &args).is_ok();
    if !shown {
        clear_exception(&mut env, "Overlay.show");
    }
    shown
}

/// Sets the status line at the bottom: what the game is doing, in words, while it does it.
pub fn status(app: &AndroidApp, text: &str) -> bool {
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
        return false;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return false;
    };
    let activity = unsafe { jni::objects::JObject::from_raw(app.activity_as_ptr().cast()) };
    let Some(class) = class(&mut env, &activity, "dev/rerbr/android/Overlay") else {
        return false;
    };
    let Ok(text) = env.new_string(text) else {
        return false;
    };
    let text: jni::objects::JObject = text.into();
    let args = [jni::objects::JValue::Object(&activity), jni::objects::JValue::Object(&text)];
    let shown = env.call_static_method(&class, "status", OVERLAY, &args).is_ok();
    if !shown {
        clear_exception(&mut env, "Overlay.status");
    }
    shown
}

/// Paints the touch controls where they are touched, from the same `touch::Layout` the input reads, so the zones on the
/// screen are the zones under the thumbs. The view takes no touch of its own: every finger still reaches the game.
///
/// Called while a thumb moves, so the call's local references are popped with it: a native thread that keeps its
/// references grows the table until the process aborts, and a drive is minutes long. A failure is answered with its
/// reason rather than a `false`, because a view that is never added looks exactly like one that is not drawn.
pub fn controls(
    app: &AndroidApp,
    layout: &crate::touch::Layout,
    controls: crate::touch::Controls,
) -> Result<(), String> {
    // SAFETY: the activity outlives the call, as in `call`.
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
        return Err("no Java VM".to_owned());
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return Err("the thread could not attach to the Java VM".to_owned());
    };
    let mut fractions = Vec::with_capacity(18);
    fractions.push(layout.steering);
    fractions.push(layout.deadzone);
    fractions.extend_from_slice(&layout.brake);
    fractions.extend_from_slice(&layout.throttle);
    fractions.extend_from_slice(&layout.handbrake);
    fractions.extend_from_slice(&layout.recover);
    let state = [
        controls.steering,
        controls.throttle,
        controls.brake,
        if controls.handbrake { 1.0 } else { 0.0 },
        if controls.recover { 1.0 } else { 0.0 },
    ];
    let shown = env.with_local_frame(12, |env| controls_in(env, app, &fractions, &state)).map_err(|e| e.to_string())?;
    shown
}

/// The body of [`controls`], inside its local reference frame: `Ok(None)` when the call reached Java and the view is
/// there, `Ok(Some(reason))` when Java said it could not be added, `Err` when the call itself failed.
fn controls_in(
    env: &mut jni::JNIEnv,
    app: &AndroidApp,
    fractions: &[f32],
    state: &[f32; 5],
) -> jni::errors::Result<Result<(), String>> {
    let activity = unsafe { jni::objects::JObject::from_raw(app.activity_as_ptr().cast()) };
    let Some(class) = class(env, &activity, CONTROLS) else {
        return Ok(Err(format!("{CONTROLS} is not in the APK")));
    };
    let boxes = env.new_float_array(fractions.len() as i32)?;
    let thumbs = env.new_float_array(state.len() as i32)?;
    env.set_float_array_region(&boxes, 0, fractions)?;
    env.set_float_array_region(&thumbs, 0, state)?;
    let boxes: jni::objects::JObject = boxes.into();
    let thumbs: jni::objects::JObject = thumbs.into();
    let args = [
        jni::objects::JValue::Object(&activity),
        jni::objects::JValue::Object(&boxes),
        jni::objects::JValue::Object(&thumbs),
    ];
    let shown = env.call_static_method(&class, "show", CONTROLS_SHOW, &args).and_then(|value| value.z());
    let shown = match shown {
        Ok(shown) => shown,
        Err(e) => {
            clear_exception(env, "Controls.show");
            return Ok(Err(format!("Controls.show threw: {e}")));
        }
    };
    if shown {
        return Ok(Ok(()));
    }
    clear_exception(env, "Controls.show");
    // Java kept the reason its view could not be added; it is the only thing that says which way it failed.
    let reason = match env.call_static_method(&class, "failure", "()Ljava/lang/String;", &[]) {
        Ok(value) => match value.l() {
            Ok(object) if !object.is_null() => {
                let text = jni::objects::JString::from(object);
                env.get_string(&text).map(|text| String::from(text)).unwrap_or_default()
            }
            _ => String::new(),
        },
        Err(_) => String::new(),
    };
    let reason = if reason.is_empty() { "Controls.show said no".to_owned() } else { reason };
    clear_exception(env, "Controls.failure");
    Ok(Err(reason))
}

/// The process's proportional set size in bytes (`Overlay.memory`); 0 when the phone does not say.
pub fn memory(app: &AndroidApp) -> u64 {
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
        return 0;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return 0;
    };
    let activity = unsafe { jni::objects::JObject::from_raw(app.activity_as_ptr().cast()) };
    let Some(class) = class(&mut env, &activity, "dev/rerbr/android/Overlay") else {
        return 0;
    };
    match env.call_static_method(&class, "memory", "()J", &[]) {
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
