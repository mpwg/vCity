// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{env, fs, path::PathBuf, process::Command};

fn output(command: &mut Command) -> String {
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

#[test]
#[ignore = "Benötigt Android SDK, NDK, JDK und das Rust-Ziel aarch64-linux-android auf macOS"]
fn apk_contains_current_assets_and_preserves_its_signature_across_clean_builds() {
    let tools = PathBuf::from(env::var_os("ANDROID_HOME").unwrap()).join("build-tools/37.0.0");
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../target/test-apk-{}", std::process::id()));
    fs::create_dir_all(project.join("src")).unwrap();
    fs::create_dir_all(project.join("assets")).unwrap();
    fs::write(
        project.join("Cargo.toml"),
        "[workspace]\n[package]\nname='vcity'\nversion='0.1.0'\nedition='2024'\n[lib]\ncrate-type=['cdylib']\n",
    )
    .unwrap();
    fs::write(
        project.join("src/lib.rs"),
        "#[unsafe(no_mangle)] pub extern \"C\" fn ANativeActivity_onCreate() {}",
    )
    .unwrap();
    output(
        Command::new(env!("CARGO"))
            .args(["generate-lockfile", "--offline"])
            .current_dir(&project),
    );
    let apk = project.join("target/vCity.apk");
    let package = || {
        output(
            Command::new(env!("CARGO_BIN_EXE_xtask"))
                .arg("android")
                .current_dir(&project),
        );
        output(
            Command::new(tools.join("apksigner"))
                .args(["verify", "--print-certs"])
                .arg(&apk),
        )
    };
    fs::write(project.join("assets/retired.json"), "{}").unwrap();
    let signature = package();
    fs::remove_dir_all(project.join("target")).unwrap();
    fs::remove_file(project.join("assets/retired.json")).unwrap();
    fs::write(project.join("assets/city.json"), "[42]").unwrap();
    assert_eq!(package(), signature);
    let manifest = output(
        Command::new(tools.join("aapt2"))
            .args(["dump", "badging", "--include-meta-data"])
            .arg(&apk),
    );
    for expected in [
        "package: name='de.vcity.game'",
        &format!("versionName='{}'", env!("CARGO_PKG_VERSION")),
        "minSdkVersion:'28'",
        "targetSdkVersion:'37'",
        "application-icon-",
        "launchable-activity: name='android.app.NativeActivity'",
        "name='android.app.lib_name' value='vcity'",
        "name='android.hardware.vulkan.version' version='4194304'",
        "android.hardware.screen.landscape",
        "native-code: 'arm64-v8a'",
    ] {
        assert!(manifest.contains(expected), "{expected} in {manifest}");
    }
    let tree = output(
        Command::new(tools.join("aapt2"))
            .args(["dump", "xmltree", "--file", "AndroidManifest.xml"])
            .arg(&apk),
    );
    for attr in ["hasCode", "extractNativeLibs"] {
        assert!(
            tree.lines()
                .any(|line| line.contains(attr) && line.ends_with("=false")),
            "{tree}"
        );
    }
    let aligned = output(
        Command::new(tools.join("zipalign"))
            .args(["-c", "-v", "-P", "16", "4"])
            .arg(&apk),
    );
    assert!(
        aligned.contains("lib/arm64-v8a/libvcity.so (OK)"),
        "{aligned}"
    );
    assert!(!aligned.contains("retired.json"));
    assert_eq!(
        output(
            Command::new("unzip")
                .arg("-p")
                .arg(&apk)
                .arg("assets/city.json")
        ),
        "[42]"
    );
    fs::remove_dir_all(project).unwrap();
}
