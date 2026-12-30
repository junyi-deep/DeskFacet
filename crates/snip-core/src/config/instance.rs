//! Hold the configuration lock(s) for the full lifetime of the application.
use super::Config;
use std::{
    fs::{self, File, TryLockError},
    path::Path,
};

#[derive(Debug)]
pub enum StartError {
    AlreadyRunning,
    #[cfg(target_os = "macos")]
    LegacyRunning,
    Io(std::io::Error),
}

fn lock(path: &Path) -> Result<File, StartError> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(StartError::Io)?;
    file.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => StartError::AlreadyRunning,
        TryLockError::Error(e) => StartError::Io(e),
    })?;
    Ok(file)
}

pub struct Instance {
    _current: File,
    #[cfg(target_os = "macos")]
    _legacy: Option<File>,
}

pub fn acquire(extension: &str) -> Result<Instance, StartError> {
    #[cfg(target_os = "macos")]
    if extension == "lock" {
        let root = dirs::config_dir().expect("user configuration directory");
        return acquire_macos(&root, Config::path);
    }
    let path = Config::path().with_extension(extension);
    fs::create_dir_all(path.parent().unwrap()).map_err(StartError::Io)?;
    Ok(Instance {
        _current: lock(&path)?,
        #[cfg(target_os = "macos")]
        _legacy: None,
    })
}

#[cfg(target_os = "macos")]
fn acquire_macos(
    root: &Path,
    resolve: impl FnOnce() -> std::path::PathBuf,
) -> Result<Instance, StartError> {
    let legacy = root.join(super::LEGACY_DIRECTORY);
    let old_path = legacy.join("config.lock");
    let lock_legacy = || {
        lock(&old_path).map_err(|err| match err {
            StartError::AlreadyRunning => StartError::LegacyRunning,
            other => other,
        })
    };

    // macOS can rename a directory even when another process holds the lock.
    // Take the lock before the first migration. It moves with the directory.
    let migrating = !root.join(super::CONFIG_DIRECTORY).exists() && legacy.is_dir();
    let mut old = migrating.then(lock_legacy).transpose()?;
    let path = resolve().with_extension("lock");
    if path == old_path {
        // Migration failed. Continue using the original directory only.
        return Ok(Instance {
            _current: match old {
                Some(lock) => lock,
                None => lock_legacy()?,
            },
            _legacy: None,
        });
    }
    fs::create_dir_all(path.parent().unwrap()).map_err(StartError::Io)?;
    // Check the current lock first on subsequent starts so a second launch
    // of DeskFacet isn't reported as an older version.
    // An old process can recreate its directory immediately after rename.
    // Identify the held file by inode instead of testing directory existence.
    let migrated = if let Some(guard) = &old {
        use std::os::unix::fs::MetadataExt;
        let held = guard.metadata().map_err(StartError::Io)?;
        path.metadata()
            .is_ok_and(|current| (current.dev(), current.ino()) == (held.dev(), held.ino()))
    } else {
        false
    };
    let current = if migrated {
        fs::create_dir_all(&legacy).map_err(StartError::Io)?;
        old.take().expect("migration holds the original lock")
    } else {
        lock(&path)?
    };
    // Historical installers could leave a runnable login item. Never create
    // the old configuration directory on a clean installation.
    if old.is_none() && legacy.is_dir() {
        old = Some(lock_legacy()?);
    }
    Ok(Instance {
        _current: current,
        _legacy: old,
    })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn start(root: &Path) -> Result<Instance, StartError> {
        acquire_macos(root, || Config::path_in(root))
    }

    #[test]
    fn clean_install_has_only_current_lock_and_releases_on_exit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let app = start(root).unwrap();
        assert!(!root.join("Simple Snip").exists());
        assert!(matches!(start(root), Err(StartError::AlreadyRunning)));
        drop(app);
        assert!(start(root).is_ok());
    }

    #[test]
    fn separate_profile_locks_exclude_both_launch_orders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let legacy = root.join("Simple Snip/config.lock");
        fs::create_dir(legacy.parent().unwrap()).unwrap();
        fs::create_dir(root.join("DeskFacet")).unwrap();
        let previous = lock(&legacy).unwrap();
        assert!(matches!(start(root), Err(StartError::LegacyRunning)));
        drop(previous);
        let app = start(root).unwrap();
        assert!(matches!(lock(&legacy), Err(StartError::AlreadyRunning)));
        assert!(matches!(start(root), Err(StartError::AlreadyRunning)));
        drop(app);
        assert!(lock(&legacy).is_ok());
    }

    #[test]
    fn never_migrate_under_an_active_legacy_process_then_lock_both_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let legacy = root.join("Simple Snip/config.lock");
        fs::create_dir(legacy.parent().unwrap()).unwrap();
        fs::write(legacy.with_extension("toml"), "settings").unwrap();
        let previous = lock(&legacy).unwrap();
        assert!(matches!(start(root), Err(StartError::LegacyRunning)));
        assert!(!root.join("DeskFacet").exists());
        drop(previous);
        let app = start(root).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("DeskFacet/config.toml")).unwrap(),
            "settings"
        );
        assert!(!legacy.with_extension("toml").exists());
        assert!(matches!(lock(&legacy), Err(StartError::AlreadyRunning)));
        assert!(matches!(start(root), Err(StartError::AlreadyRunning)));
        drop(app);
        assert!(start(root).is_ok());
    }

    #[test]
    fn handles_failed_migration_and_legacy_restart_during_migration() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let legacy = root.join("Simple Snip/config.lock");
        fs::create_dir(legacy.parent().unwrap()).unwrap();
        let app = acquire_macos(root, || legacy.with_extension("toml")).unwrap();
        assert!(matches!(lock(&legacy), Err(StartError::AlreadyRunning)));
        drop(app);

        let mut previous = None;
        let result = acquire_macos(root, || {
            let current = Config::path_in(root);
            fs::create_dir(legacy.parent().unwrap()).unwrap();
            previous = Some(lock(&legacy).unwrap());
            current
        });
        assert!(matches!(result, Err(StartError::LegacyRunning)));
        drop(previous);
        assert!(start(root).is_ok());
    }
}
