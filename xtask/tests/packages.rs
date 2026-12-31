// SPDX-License-Identifier: AGPL-3.0-or-later

use std::process::Command;

fn xtask() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
}

#[test]
fn rejects_missing_or_unknown_platform() {
    for args in [vec![], vec!["wrong"]] {
        assert!(!xtask().args(args).output().unwrap().status.success());
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use std::{fs, path::PathBuf};

    fn fixture() -> PathBuf {
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../target/test-app-{}", std::process::id()));
        fs::create_dir_all(project.join("src")).unwrap();
        fs::create_dir_all(project.join("assets")).unwrap();
        fs::write(
            project.join("Cargo.toml"),
            format!(
                "[workspace]\n[package]\nname='vcity'\nversion='{}'\nedition='2024'\n",
                env!("CARGO_PKG_VERSION"),
            ),
        )
        .unwrap();
        fs::write(
            project.join("src/main.rs"),
            r#"
            fn main() {
                let executable = std::env::current_exe().unwrap();
                let file = executable.parent().unwrap().join("../Resources/assets/scene.json");
                print!("{} {}", env!("CARGO_PKG_VERSION"), std::fs::read_to_string(file).unwrap());
            }
        "#,
        )
        .unwrap();
        assert!(
            Command::new(env!("CARGO"))
                .args(["generate-lockfile", "--offline"])
                .current_dir(&project)
                .status()
                .unwrap()
                .success()
        );
        project
    }

    #[test]
    fn mac_app_runs_with_current_version_and_only_current_assets_outside_checkout() {
        let project = fixture();
        let package = || xtask().current_dir(&project).arg("macos").status().unwrap();
        let app = project.join("target/vCity.app");
        let assets = project.join("assets");
        fs::write(assets.join("retired.json"), "{}").unwrap();
        assert!(package().success());
        fs::remove_file(assets.join("retired.json")).unwrap();
        fs::write(assets.join("scene.json"), "[42]").unwrap();
        assert!(package().success());
        assert!(app.is_dir(), "missing app bundle");
        assert!(!app.join("Contents/Resources/assets/retired.json").exists());
        let get = |key| {
            let out = Command::new("plutil")
                .args(["-extract", key, "raw", "-o", "-"])
                .arg(app.join("Contents/Info.plist"))
                .output()
                .unwrap();
            assert!(out.status.success());
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        assert_eq!(get("CFBundleIdentifier"), "de.vcity.game");
        assert!(
            app.join("Contents/Resources")
                .join(get("CFBundleIconFile"))
                .is_file()
        );
        assert!(
            Command::new("codesign")
                .args(["--verify", "--strict"])
                .arg(&app)
                .status()
                .unwrap()
                .success()
        );
        let bin = app.join("Contents/MacOS").join(get("CFBundleExecutable"));
        let output = Command::new(bin).current_dir("/").output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            output.stdout,
            format!("{} [42]", get("CFBundleShortVersionString")).as_bytes()
        );
        fs::remove_dir_all(project).unwrap();
    }
}
