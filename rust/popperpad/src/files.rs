//! File operations with the errors that Python raises for them.

use popperpad_core::pyrepr::repr_str;
use popperpad_core::{Error, Result};
use rustix::fs::{utimensat, AtFlags, Timespec, Timestamps, CWD, UTIME_NOW};
use rustix::io::Errno;
use std::collections::BTreeSet;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

/// Python's `OSError` for an operation on a path: `[Errno 2] No such file or directory: 'path'`.
#[must_use]
pub fn os_error(error: &io::Error, path: &Path) -> Error {
    let shown = repr_str(&path.to_string_lossy());
    Error::new(class_of(error), format!("{}: {shown}", without_path(error)))
}

/// The same without a path, as for a read from an open file.
#[must_use]
pub fn os_error_without_path(error: &io::Error) -> Error {
    Error::new(class_of(error), without_path(error))
}

fn without_path(error: &io::Error) -> String {
    let text = error.to_string();
    match error.raw_os_error() {
        Some(code) => {
            let suffix = format!(" (os error {code})");
            let reason = text.strip_suffix(&suffix).unwrap_or(&text);
            format!("[Errno {code}] {reason}")
        }
        None => text,
    }
}

fn class_of(error: &io::Error) -> &'static str {
    match error.kind() {
        ErrorKind::NotFound => "FileNotFoundError",
        ErrorKind::PermissionDenied => "PermissionError",
        ErrorKind::AlreadyExists => "FileExistsError",
        ErrorKind::IsADirectory => "IsADirectoryError",
        ErrorKind::NotADirectory => "NotADirectoryError",
        ErrorKind::BrokenPipe => "BrokenPipeError",
        ErrorKind::ConnectionRefused => "ConnectionRefusedError",
        ErrorKind::ConnectionReset => "ConnectionResetError",
        ErrorKind::ConnectionAborted => "ConnectionAbortedError",
        ErrorKind::Interrupted => "InterruptedError",
        ErrorKind::TimedOut => "TimeoutError",
        ErrorKind::WouldBlock => "BlockingIOError",
        _ => "OSError",
    }
}

/// Python's `Path.resolve()`: an absolute path without links. Parts that do not exist stay as they are.
pub fn resolve(path: &Path) -> Result<PathBuf> {
    let start = if path.is_absolute() {
        PathBuf::from("/")
    } else {
        std::env::current_dir().map_err(|error| os_error_without_path(&error))?
    };
    follow(start, path, &mut BTreeSet::new()).map_err(|looping| {
        let shown = repr_str(&looping.to_string_lossy());
        Error::new("RuntimeError", format!("Symlink loop from {shown}"))
    })
}

/// `rest`, seen from the folder `path`. The error is the path at which a link leads back to itself.
fn follow(
    mut path: PathBuf,
    rest: &Path,
    open_links: &mut BTreeSet<PathBuf>,
) -> Result<PathBuf, PathBuf> {
    let mut parts = rest.components();
    while let Some(part) = parts.next() {
        match part {
            Component::RootDir => path = PathBuf::from("/"),
            Component::ParentDir => _ = path.pop(),
            Component::CurDir | Component::Prefix(_) => {}
            Component::Normal(name) => {
                let next = path.join(name);
                let Ok(target) = fs::read_link(&next) else {
                    path = next;
                    continue;
                };
                if !open_links.insert(next.clone()) {
                    return Err(next.join(parts.as_path()));
                }
                path = follow(path, &target, open_links)
                    .map_err(|looping| looping.join(parts.as_path()))?;
                open_links.remove(&next);
            }
        }
    }
    Ok(path)
}

/// Python's `Path.exists()`: a link that leads nowhere does not exist, and neither does a path through a file.
pub fn exists(path: &Path) -> Result<bool> {
    match fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(error) => match Errno::from_io_error(&error) {
            Some(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => Ok(false),
            _ => Err(os_error(&error, path)),
        },
    }
}

/// Python's `Path.read_bytes()`.
pub fn read(path: &Path) -> Result<Vec<u8>> {
    let mut file = File::open(path).map_err(|error| os_error(&error, path))?;
    let mut data = Vec::new();
    match file.read_to_end(&mut data) {
        Ok(_) => Ok(data),
        // Python does not open a folder.
        Err(error) if error.kind() == ErrorKind::IsADirectory => Err(os_error(&error, path)),
        Err(error) => Err(os_error_without_path(&error)),
    }
}

/// Python's `Path.write_bytes(data)`.
pub fn write(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = File::create(path).map_err(|error| os_error(&error, path))?;
    let written = file.write_all(data);
    written.map_err(|error| os_error_without_path(&error))
}

/// A file's bytes, or none if there is no such file.
pub fn read_if_exists(path: &Path) -> Result<Vec<u8>> {
    if exists(path)? {
        read(path)
    } else {
        Ok(Vec::new())
    }
}

/// Python's `Path.mkdir(parents=True, exist_ok=True)`.
pub fn make_folders(path: &Path) -> Result<()> {
    let make = || DirBuilder::new().mode(0o777).create(path);
    let made = match (make(), path.parent()) {
        (Err(error), Some(parent)) if error.kind() == ErrorKind::NotFound => {
            make_folders(parent)?;
            make()
        }
        (made, _) => made,
    };
    match made {
        Err(error) if !path.is_dir() => Err(os_error(&error, path)),
        _ => Ok(()),
    }
}

/// Python's `Path.touch(mode=0o600)`: one that exists gets a new time, and need not be writable for that.
pub fn touch(path: &Path) -> Result<()> {
    let now = Timespec {
        tv_sec: 0,
        tv_nsec: UTIME_NOW,
    };
    let times = Timestamps {
        last_access: now,
        last_modification: now,
    };
    if utimensat(CWD, path, &times, AtFlags::empty()).is_ok() {
        return Ok(());
    }
    let opened = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path);
    opened.map(drop).map_err(|error| os_error(&error, path))
}

/// Give a file new content, so that anyone who opens it finds all of the old or all of the new. The bytes are synced,
/// the file's name is not: see [`sync_folder`].
pub fn replace(path: &Path, content: &[&[u8]]) -> Result<()> {
    let folder = path.parent().unwrap_or(path);
    let mut prefix = path.file_name().unwrap_or_default().to_owned();
    prefix.push(".");
    let mut tried = PathBuf::new();
    // Until it has its name, dropping the file removes it.
    let file = tempfile::Builder::new()
        .prefix(&prefix)
        .suffix(".tmp")
        .make_in(folder, |path| {
            path.clone_into(&mut tried);
            let mut new = OpenOptions::new();
            new.write(true).create_new(true).mode(0o600).open(path)
        })
        .map_err(|error| os_error(&error, &tried))?;
    let mut open = file.as_file();
    let written = open
        .set_permissions(Permissions::from_mode(0o600))
        .and_then(|()| content.iter().try_for_each(|part| open.write_all(part)))
        .and_then(|()| open.sync_all());
    written.map_err(|error| os_error_without_path(&error))?;
    note("write", path);
    let renamed = file.persist(path);
    renamed
        .map(drop)
        .map_err(|failed| os_error(&failed.error, path))
}

/// Make the names in a folder survive a power cut. Returns whether that worked: some file systems do not support it.
pub fn sync_folder(folder: &Path) -> bool {
    note("sync", folder);
    File::open(folder)
        .and_then(|folder| folder.sync_all())
        .is_ok()
}

/// Keep others who lock the same file out until the returned file is dropped.
pub fn lock(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .map_err(|error| os_error(&error, path))?;
    file.lock().map_err(|error| os_error_without_path(&error))?;
    Ok(file)
}

/// Tells the tests about a write that has to survive a power cut. Files do not show whether it was synced.
fn note(_step: &str, _path: &Path) {
    #[cfg(test)]
    tests::STEPS.with_borrow_mut(|steps| {
        let name = _path.file_name().unwrap_or_default().to_string_lossy();
        steps.push(format!("{_step} {name}"));
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        pub static STEPS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// The steps since the last call, and those of `work`.
    pub fn steps_of(work: impl FnOnce()) -> Vec<String> {
        work();
        STEPS.take()
    }

    /// Whether `work` changes the file or its time.
    pub fn changed_by(path: &Path, work: impl FnOnce()) -> bool {
        let long_ago = std::time::SystemTime::UNIX_EPOCH;
        let file = File::options().write(true).open(path).expect("a file");
        file.set_modified(long_ago).expect("another time");
        work();
        let time = fs::metadata(path).expect("a file").modified();
        time.expect("a time") != long_ago
    }

    #[test]
    fn a_touched_file_gets_a_new_time() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("file");
        touch(&path).expect("a new file");
        assert!(changed_by(&path, || touch(&path).expect("the same file")));
    }

    #[test]
    fn a_new_file_that_cannot_be_made_is_named() {
        let folder = tempfile::tempdir().expect("a folder");
        let error = replace(&folder.path().join("none/log"), &[b"x"]).expect_err("no such folder");
        let start = format!(
            "[Errno 2] No such file or directory: '{}/none/log.",
            folder.path().display()
        );
        assert!(error.message.starts_with(&start), "{error}");
        assert!(error.message.ends_with(".tmp'"), "{error}");
    }

    #[test]
    fn a_replacement_that_fails_leaves_no_file_behind() {
        let folder = tempfile::tempdir().expect("a folder");
        let taken = folder.path().join("taken");
        fs::create_dir(&taken).expect("a folder in the way");
        let error = replace(&taken, &[b"x"]).expect_err("a folder is in the way");
        assert_eq!(error.class, "IsADirectoryError");
        assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 1);
    }
}
