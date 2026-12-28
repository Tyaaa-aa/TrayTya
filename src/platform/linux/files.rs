//! Folders, and files that only their owner can read.
use crate::registry::Paths;
use anyhow::{Context, Result, anyhow, ensure};
use rustix::{fs::OFlags, io::Errno, process::getuid};
use std::{
    env, fs,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

pub fn folders() -> Paths {
    let at = |var: &str, default: &str| {
        let set = env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute());
        set.unwrap_or_else(|| home().join(default))
    };
    let config = at("XDG_CONFIG_HOME", ".config");
    Paths {
        autostart: config.join("autostart"),
        config: config.join("traytya"),
        state: at("XDG_STATE_HOME", ".local/state").join("traytya"),
        cache: at("XDG_CACHE_HOME", ".cache").join("traytya"),
        data: at("XDG_DATA_HOME", ".local/share").join("traytya"),
    }
}

/// Makes the folder if it is not there, for its owner only.
pub fn private_folder(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("could not make the folder {}", dir.display()))
}

/// Closes a folder of ours to everybody else, in case it was made with looser rights.
pub fn close_folder(dir: &Path) -> Result<()> {
    let Ok(m) = fs::metadata(dir) else { return Ok(()) };
    ensure!(m.uid() == getuid().as_raw(), "{} belongs to someone else, so TrayTya does not use it.", dir.display());
    if m.mode() & 0o077 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// The text of a file that nobody else can have written or put there.
pub fn read_own(path: &Path) -> Result<String> {
    let mut f = fs::OpenOptions::new().read(true).custom_flags(OFlags::NOFOLLOW.bits() as i32).open(path).map_err(|e| {
        if e.raw_os_error() == Some(Errno::LOOP.raw_os_error()) {
            anyhow!("it is a link to another file")
        } else {
            e.into()
        }
    })?;
    // Of the open file, so that it can't be exchanged in between.
    let m = f.metadata()?;
    ensure!(m.is_file(), "it is not a file");
    ensure!(m.uid() == getuid().as_raw(), "it belongs to someone else");
    ensure!(m.mode() & 0o022 == 0, "other users can change it (chmod 600 solves that)");
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(s)
}

/// A new file that only its owner can read.
pub fn create_private(path: &Path) -> Result<fs::File> {
    Ok(fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?)
}

/// A file that is only there to be locked.
pub fn lockable(path: &Path) -> Result<fs::File> {
    Ok(fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(path)?)
}

/// Tells a file from a new one with the same name.
pub fn file_id(m: &fs::Metadata) -> u64 {
    m.ino()
}

/// Will this program be gone later? An AppImage is only there while it runs, and temporary folders are emptied.
/// `mounted` is where the AppImage says it is, if we run from one.
pub fn is_passing(exe: &Path, mounted: Option<&Path>) -> bool {
    ["/tmp", "/var/tmp", "/run", "/dev/shm"].iter().any(|d| exe.starts_with(d)) || mounted.is_some_and(|m| exe.starts_with(m))
}

/// Where the AppImage we were started from is mounted. Programs started from another AppImage see its settings too.
pub fn appimage() -> Option<PathBuf> {
    env::var_os("APPIMAGE")?;
    env::var_os("APPDIR").map(PathBuf::from).filter(|p| p.is_absolute())
}

/// Copies the program into the folder, if what is there differs. Servers that run the old one keep it until they stop.
pub fn keep_program(exe: &Path, folder: &Path) -> Result<PathBuf> {
    let to = folder.join("traytya");
    let new = fs::read(exe).with_context(|| format!("could not read {}", exe.display()))?;
    let own = fs::symlink_metadata(&to).is_ok_and(|m| m.is_file() && m.uid() == getuid().as_raw() && m.mode() & 0o777 == 0o700);
    if own && fs::read(&to).is_ok_and(|old| old == new) {
        return Ok(to);
    }
    private_folder(folder)?;
    close_folder(folder)?;
    let tmp = folder.join(format!("traytya.tmp{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut f = create_private(&tmp)?;
    f.write_all(&new)?;
    f.set_permissions(fs::Permissions::from_mode(0o700))?;
    drop(f);
    fs::rename(&tmp, &to).with_context(|| format!("could not save {}", to.display()))?;
    Ok(to)
}
