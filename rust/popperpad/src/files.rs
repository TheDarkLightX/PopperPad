//! File operations with the errors that Python raises for them.

use popperpad_core::pyrepr::repr_str;
use popperpad_core::{Error, Result};
use rustix::io::Errno;
use std::collections::BTreeSet;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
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

pub fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| os_error(&error, path))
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
    let made = DirBuilder::new().recursive(true).mode(0o777).create(path);
    made.map_err(|error| os_error(&error, path))
}

/// Make sure that a file exists. A new one can only be read by its owner.
pub fn touch(path: &Path) -> Result<()> {
    let opened = OpenOptions::new()
        .append(true)
        .create(true)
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
    // Until it has its name, dropping the file removes it.
    let mut file = tempfile::Builder::new()
        .prefix(&prefix)
        .suffix(".tmp")
        .tempfile_in(folder)
        .map_err(|error| os_error(innermost(&error), folder))?;
    let written = content
        .iter()
        .try_for_each(|part| file.write_all(part))
        .and_then(|()| file.as_file().sync_all());
    written.map_err(|error| os_error_without_path(&error))?;
    note("write", path);
    let renamed = file.persist(path);
    renamed
        .map(drop)
        .map_err(|failed| os_error(&failed.error, path))
}

/// The error of the operating system that a library wrapped.
fn innermost(error: &io::Error) -> &io::Error {
    let source = error.get_ref().and_then(|inner| inner.source());
    source
        .and_then(|source| source.downcast_ref())
        .unwrap_or(error)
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
