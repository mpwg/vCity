// SPDX-License-Identifier: AGPL-3.0-or-later
//! Claim the session before creating Metal resources or loading the city.
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use objc2_foundation::NSString;
use std::{
    fs::{self, File, TryLockError},
    io::{self, Write},
    path::Path,
};

const BUNDLE: &str = "de.vcity.game";

fn claim(path: &Path) -> io::Result<Option<File>> {
    let mut lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    match lock.try_lock() {
        Ok(()) => {
            lock.set_len(0)?;
            writeln!(lock, "{}", std::process::id())?;
            Ok(Some(lock))
        }
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

fn activate(app: &NSRunningApplication) {
    if app.isHidden() {
        app.unhide();
    }
    app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
}

pub fn acquire() -> io::Result<Option<File>> {
    let home = std::env::home_dir().ok_or_else(|| io::Error::other("Benutzerordner fehlt"))?;
    let dir = home.join("Library/Application Support").join(BUNDLE);
    fs::create_dir_all(&dir)?;
    let path = dir.join("session.lock");
    let Some(owner) = claim(&path)? else {
        // A concurrent launch may still be writing its pid. Always yield to the lock.
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse()
            && let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        {
            activate(&app);
        }
        return Ok(None);
    };

    // An older bundle may already be running without a session lock.
    if with_existing_bundle(activate) {
        return Ok(None);
    }
    Ok(Some(owner))
}

fn with_existing_bundle(handle: impl FnOnce(&NSRunningApplication)) -> bool {
    let running =
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(BUNDLE));
    for app in running.to_vec() {
        if app.processIdentifier() != std::process::id() as i32
            && app.isFinishedLaunching()
            && !app.isTerminated()
        {
            handle(&app);
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires an already running vCity.app, never starts a game"]
    fn detects_an_existing_bundle_without_activating_it() {
        let expected = std::env::var("VCITY_RUNNING_PID")
            .unwrap()
            .parse::<i32>()
            .unwrap();
        assert!(with_existing_bundle(|app| assert_eq!(
            app.processIdentifier(),
            expected
        )));
    }

    #[test]
    fn one_owner_across_builds_and_restart_after_exit() {
        let path = std::env::temp_dir().join(format!("vcity-{}-test.lock", std::process::id()));
        let owner = claim(&path).unwrap().unwrap();
        assert!(claim(&path).unwrap().is_none());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().trim(),
            std::process::id().to_string()
        );
        drop(owner);
        assert!(claim(&path).unwrap().is_some());
        std::fs::remove_file(path).unwrap();
    }
}
