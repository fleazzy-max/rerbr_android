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
}
