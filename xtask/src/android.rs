// SPDX-License-Identifier: AGPL-3.0-or-later

use super::{Result, icon, run};
use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
};

const TARGET: &str = "aarch64-linux-android";
const WORK: &str = "target/android";
const LIB: &str = "lib/arm64-v8a/libvcity.so";

fn version_code(major: u32, minor: u32, patch: u32) -> Result<u32> {
    let code = u64::from(major) * 1_000_000 + u64::from(minor) * 1_000 + u64::from(patch);
    if minor >= 1_000 || patch >= 1_000 || !(1..=2_100_000_000).contains(&code) {
        return Err("Versionsnummer außerhalb des Android-Versionsschemas".into());
    }
    Ok(code as u32)
}

fn required_path(name: &str) -> Result<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .ok_or_else(|| format!("{name} ist nicht gesetzt").into())
}

fn build_library() -> Result {
    let bin = required_path("ANDROID_NDK_HOME")?.join("toolchains/llvm/prebuilt/darwin-x86_64/bin");
    let clang = bin.join("aarch64-linux-android28-clang");
    // Homebrew's rustc can precede rustup on PATH and lacks Android's standard library.
    let rustc = Command::new("rustup").args(["which", "rustc"]).output()?;
    if !rustc.status.success() {
        return Err(String::from_utf8_lossy(&rustc.stderr).into_owned().into());
    }
    run(Command::new(env!("CARGO"))
        .env("RUSTC", String::from_utf8(rustc.stdout)?.trim())
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &clang)
        .env("CC_aarch64_linux_android", &clang)
        .env(
            "CXX_aarch64_linux_android",
            bin.join("aarch64-linux-android28-clang++"),
        )
        .env("AR_aarch64_linux_android", bin.join("llvm-ar"))
        .args([
            "build",
            "--lib",
            "--release",
            "--locked",
            "-p",
            "vcity",
            "--target-dir",
            "target",
            "--target",
            TARGET,
        ]))
}

fn package(sdk: &Path, tools: &Path) -> Result {
    let code = version_code(
        env!("CARGO_PKG_VERSION_MAJOR").parse()?,
        env!("CARGO_PKG_VERSION_MINOR").parse()?,
        env!("CARGO_PKG_VERSION_PATCH").parse()?,
    )?;
    let work = Path::new(WORK);
    let resources = work.join("res");
    let icons = resources.join("mipmap-xxxhdpi");
    fs::create_dir_all(&icons)?;
    icon(192, &icons.join("vcity.png"))?;
    let aapt = tools.join("aapt2");
    let compiled = work.join("resources.zip");
    run(Command::new(&aapt)
        .args(["compile", "--dir"])
        .arg(resources)
        .arg("-o")
        .arg(&compiled))?;
    let platform = sdk.join("platforms/android-37.1/android.jar");
    let platform = if platform.exists() {
        platform
    } else {
        sdk.join("platforms/android-37/android.jar")
    };
    run(Command::new(aapt)
        .args([
            "link",
            "--manifest",
            concat!(env!("CARGO_MANIFEST_DIR"), "/AndroidManifest.xml"),
        ])
        .args([
            "--version-name",
            env!("CARGO_PKG_VERSION"),
            "--version-code",
            &code.to_string(),
        ])
        .args(["-A", "assets", "-I"])
        .arg(platform)
        .arg("-o")
        .arg(work.join("unsigned.apk"))
        .arg(compiled))?;
    fs::create_dir_all(work.join("lib/arm64-v8a"))?;
    fs::copy(
        format!("target/{TARGET}/release/libvcity.so"),
        work.join(LIB),
    )?;
    run(Command::new("zip")
        .current_dir(work)
        .args(["-q", "-0", "unsigned.apk", LIB]))?;
    run(Command::new(tools.join("zipalign"))
        .current_dir(work)
        .args(["-f", "-P", "16", "4", "unsigned.apk", "vCity.apk"]))
}

fn sign(tools: &Path) -> Result {
    // Keep the local debug key outside Cargo's cleanable target directory.
    let key = ".android/vcity-debug.keystore";
    if !Path::new(key).exists() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(".android")?;
        run(
            Command::new(required_path("JAVA_HOME")?.join("bin/keytool")).args([
                "-genkeypair",
                "-keystore",
                key,
                "-storepass",
                "android",
                "-alias",
                "androiddebugkey",
                "-dname",
                "CN=vCity Android Debug",
                "-keyalg",
                "RSA",
                "-keysize",
                "2048",
                "-validity",
                "10000",
            ]),
        )?;
    }
    let apk = Path::new(WORK).join("vCity.apk");
    let signer = tools.join("apksigner");
    run(Command::new(&signer)
        .args([
            "-J-enable-native-access=ALL-UNNAMED",
            "sign",
            "--ks",
            key,
            "--ks-pass",
            "pass:android",
            "--v4-signing-enabled",
            "false",
        ])
        .arg(&apk))?;
    run(Command::new(signer)
        .args(["-J-enable-native-access=ALL-UNNAMED", "verify"])
        .arg(&apk))?;
    run(Command::new(tools.join("zipalign"))
        .args(["-c", "-P", "16", "4"])
        .arg(&apk))?;
    fs::rename(apk, "target/vCity.apk")?;
    println!("target/vCity.apk");
    Ok(())
}

pub fn build() -> Result {
    let sdk = required_path("ANDROID_HOME")?;
    let tools = sdk.join("build-tools/37.0.0");
    build_library()?;
    package(&sdk, &tools)?;
    sign(&tools)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_codes_increase_without_overlapping_components() {
        assert_eq!(version_code(0, 1, 0).unwrap(), 1_000);
        assert_eq!(version_code(1, 2, 3).unwrap(), 1_002_003);
        assert!(version_code(1, 2, 1_000).is_err());
        assert!(version_code(1, 1_000, 0).is_err());
        assert!(version_code(u32::MAX, 0, 0).is_err());
    }
}
