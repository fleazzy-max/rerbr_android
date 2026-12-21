//! The build's commit, so a log names the build it came from: the version string alone was the same across every APK
//! of a session, and a log that cannot be tied to a commit is a log that has to be guessed about.
fn main() {
    let commit = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "unknown".to_owned());
    println!("cargo:rustc-env=RBR_COMMIT={commit}");
    println!("cargo:rerun-if-changed=../../.git/HEAD");

    // `rbr-standalone` reaches `rbr-image` through `rbr-btb`, and `rbr-image` compiles an ISPC kernel with a C++
    // compiler, so the library carries an exception table naming the Itanium personality routine
    // `__gxx_personality_v0`. Android has no C++ runtime of its own and the library is linked `BIND_NOW`, so the
    // loader must resolve that name at `dlopen`: with nothing defining it, `System.loadLibrary("rbr_android")` fails,
    // the `Native` class's static block throws, and the start screen reports `NoClassDefFoundError:
    // dev.rerbr.android.Native` and never starts the game. The NDK's static C++ runtime defines it inside the
    // library, so the APK needs no second `.so` and no load order. Desktop builds link no C++ and are untouched.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-lib=static=c++_static");
        println!("cargo:rustc-link-lib=static=c++abi");
    }
}
