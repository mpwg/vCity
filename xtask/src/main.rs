// SPDX-License-Identifier: AGPL-3.0-or-later

use std::{env, fs, path::Path, process::Command};

mod android;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const TARGET: &str = "aarch64-apple-darwin";

fn main() -> Result {
    let mut args = env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (Some("macos"), None) => macos(),
        (Some("android"), None) => android::build(),
        _ => Err("Aufruf im Projektordner: cargo run --locked -p xtask -- <macos|android>".into()),
    }
}

fn run(cmd: &mut Command) -> Result {
    let status = cmd.status().map_err(|e| format!("{cmd:?}: {e}"))?;
    if !status.success() {
        return Err(format!("{cmd:?}: {status}").into());
    }
    Ok(())
}

fn build_binary() -> Result {
    run(Command::new(env!("CARGO")).args([
        "build",
        "--release",
        "--locked",
        "-p",
        "vcity",
        "--bin",
        "vcity",
        "--target-dir",
        "target",
        "--target",
        TARGET,
    ]))
}

fn icon(size: u32, dest: &Path) -> Result {
    let pixels = size.to_string();
    run(Command::new("sips")
        .args(["-s", "format", "png", "-z", &pixels, &pixels])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/vcity.svg"))
        .arg("--out")
        .arg(dest)
        .stdout(std::process::Stdio::null()))
}

fn macos() -> Result {
    build_binary()?;

    let work = Path::new("target/macos");
    let app = work.join("vCity.app");
    let contents = app.join("Contents");
    let resources = contents.join("Resources");
    if app.exists() {
        fs::remove_dir_all(&app)?;
    }
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir_all(&resources)?;
    fs::copy(
        format!("target/{TARGET}/release/vcity"),
        contents.join("MacOS/vcity"),
    )?;
    fs::write(
        contents.join("Info.plist"),
        include_str!("../Info.plist").replace("{version}", env!("CARGO_PKG_VERSION")),
    )?;
    run(Command::new("cp").args(["-R", "assets"]).arg(&resources))?;

    let iconset = work.join("vCity.iconset");
    fs::create_dir_all(&iconset)?;
    for size in [16, 32, 128, 256, 512] {
        icon(size, &iconset.join(format!("icon_{size}x{size}.png")))?;
        icon(
            size * 2,
            &iconset.join(format!("icon_{size}x{size}@2x.png")),
        )?;
    }
    run(Command::new("iconutil")
        .args(["-c", "icns", "-o"])
        .arg(resources.join("vCity.icns"))
        .arg(&iconset))?;
    run(Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app))?;
    run(Command::new("codesign")
        .args(["--verify", "--strict"])
        .arg(&app))?;

    let output = Path::new("target/vCity.app");
    if output.exists() {
        fs::remove_dir_all(output)?;
    }
    fs::rename(app, output)?;
    println!("{}", output.display());
    Ok(())
}
