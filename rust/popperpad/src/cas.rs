//! The content-addressed store: every object and blob in a file named after its hash,
//! `objects/sha256/ab/<62 more hex digits>` under the store's root.
//!
//! An object survives a power cut once its file, its name in `ab` and the names of the folders above it, up to the
//! root, are synced. Whoever returns a ref must have synced them, even when the object or the folder was there
//! already: the process that made it may have been stopped before its own sync.

use crate::files;
use indexmap::IndexSet;
use popperpad_core::canonical::canonical_json_bytes;
use popperpad_core::codec::sha256_bytes;
use popperpad_core::error::require;
use popperpad_core::json::loads_utf8;
use popperpad_core::refs::hex_pair;
use popperpad_core::{Json, Result};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// An object that is in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub reference: String,
    pub path: PathBuf,
    /// None if the object was there already.
    pub bytes_written: usize,
}

#[derive(Debug)]
pub struct Store {
    /// The folder of the objects, the folder above it, and the root.
    above: [PathBuf; 3],
    /// Folders whose own name this store has seen and then synced. Only saves repeated syncs.
    settled: BTreeSet<PathBuf>,
}

impl Store {
    pub fn new(root: &Path) -> Result<Self> {
        let root = files::resolve(root)?;
        let above = [root.join("objects/sha256"), root.join("objects"), root];
        Ok(Self {
            above,
            settled: BTreeSet::new(),
        })
    }

    fn path_of(&self, reference: &str) -> Result<PathBuf> {
        let pair = hex_pair(reference);
        require(pair.is_some(), "invalid ref (expected sha256:<64hex>)")?;
        let (folder, name) = pair.expect("checked");
        Ok(self.above[0].join(folder).join(name))
    }

    /// Store several objects. They are durable once the batch is dropped, which syncs each folder once instead of
    /// once per object. That also happens after a failure, so the objects before it are as durable as single puts.
    pub fn batch(&mut self) -> Batch<'_> {
        Batch {
            store: self,
            folders: IndexSet::new(),
        }
    }

    pub fn put(&mut self, data: &[u8]) -> Result<Stored> {
        self.batch().put(data)
    }

    pub fn put_json(&mut self, value: &Json) -> Result<Stored> {
        self.put(&canonical_json_bytes(value)?)
    }

    pub fn get(&self, reference: &str) -> Result<Vec<u8>> {
        let data = files::read(&self.path_of(reference)?)?;
        let is_intact = sha256_bytes(&data) == reference;
        require(is_intact, "CAS corruption: object hash mismatch on read")?;
        Ok(data)
    }

    /// Whether the stored file for `reference` contains exactly `data`, for a caller that kept bytes it has
    /// verified. A `false` gives no reason: [`Store::get`] does.
    #[must_use]
    pub fn holds(&self, reference: &str, data: &[u8]) -> bool {
        self.path_of(reference)
            .and_then(|path| files::read(&path))
            .is_ok_and(|stored| stored == data)
    }

    pub fn get_json(&self, reference: &str) -> Result<Json> {
        parse_json(&self.get(reference)?)
    }

    /// Sync the given folders, then the parent of every folder on the way that is not settled yet.
    fn sync_names(&mut self, folders: &IndexSet<PathBuf>) {
        let unsettled: Vec<&PathBuf> = folders
            .iter()
            .chain(&self.above)
            .filter(|folder| !self.settled.contains(*folder))
            .collect();
        let parents = unsettled.iter().filter_map(|folder| folder.parent());
        let wanted: IndexSet<&Path> = folders
            .iter()
            .map(PathBuf::as_path)
            .chain(parents)
            .collect();
        let synced: BTreeSet<&Path> = wanted
            .into_iter()
            .filter(|folder| files::sync_folder(folder))
            .collect();
        let settled: Vec<PathBuf> = unsettled
            .into_iter()
            .filter(|folder| {
                folder
                    .parent()
                    .is_some_and(|parent| synced.contains(parent))
            })
            .cloned()
            .collect();
        self.settled.extend(settled);
    }
}

/// The JSON of an object's bytes, which must be in its one canonical form.
pub fn parse_json(data: &[u8]) -> Result<Json> {
    let value = loads_utf8(data)?;
    let is_canonical = canonical_json_bytes(&value)? == data;
    require(
        is_canonical,
        "CAS JSON is not canonical (integrity check failed)",
    )?;
    Ok(value)
}

/// Objects whose folders are synced when this is dropped.
pub struct Batch<'store> {
    store: &'store mut Store,
    /// In the order of their first use, so that the order of the syncs is always the same.
    folders: IndexSet<PathBuf>,
}

impl Batch<'_> {
    pub fn put(&mut self, data: &[u8]) -> Result<Stored> {
        let reference = sha256_bytes(data);
        let path = self.store.path_of(&reference)?;
        let folder = path.parent().expect("an object is in a folder").to_owned();
        if files::exists(&path)? {
            let current = files::read(&path)?;
            require(
                current == data,
                "CAS corruption: existing object hash mismatch",
            )?;
            self.folders.insert(folder);
            return Ok(Stored {
                reference,
                path,
                bytes_written: 0,
            });
        }
        if !folder.is_dir() {
            // It is new, or someone has removed it since this store synced its name.
            let Store { above, settled } = &mut *self.store;
            for known in std::iter::once(&folder).chain(&*above) {
                if !known.is_dir() {
                    settled.remove(known);
                }
            }
            files::make_folders(&folder)?;
        }
        // The same folder, unless the path is a link that leads nowhere yet.
        let target = files::resolve(&path)?;
        let written_in = target
            .parent()
            .expect("an object is in a folder")
            .to_owned();
        if !written_in.is_dir() {
            files::make_folders(&written_in)?;
        }
        files::replace(&target, &[data])?;
        self.folders.insert(folder);
        self.folders.insert(written_in);
        require(
            files::read(&path)? == data,
            "CAS corruption: written object hash mismatch",
        )?;
        Ok(Stored {
            reference,
            path,
            bytes_written: data.len(),
        })
    }
}

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        if !self.folders.is_empty() {
            self.store.sync_names(&self.folders);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::steps_of;

    /// Every object is written before the names that lead to it are synced. The first use of a store syncs all of
    /// those names, because the process that made the folders may have been stopped before it did.
    #[test]
    fn whoever_returns_a_ref_has_synced_the_names_that_lead_to_it() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().join("pad/cas");
        let hashes = [b"a", b"b"].map(|data| sha256_bytes(data)["sha256:".len()..].to_owned());
        let [a, b] = hashes.each_ref().map(|hash| hash.split_at(2));
        let written =
            |hash: (&str, &str)| [format!("write {}", hash.1), format!("sync {}", hash.0)];
        let above = ["sync sha256", "sync objects", "sync cas", "sync pad"].map(str::to_owned);
        let puts = |store: &mut Store, all: &[&[u8]]| {
            steps_of(|| {
                let mut batch = store.batch();
                for data in all {
                    batch.put(data).expect("a stored object");
                }
            })
        };

        let mut store = Store::new(&root).expect("a store");
        assert_eq!(
            puts(&mut store, &[b"a"]),
            [&written(a)[..], &above].concat()
        );
        // Known folders are not synced again, but the object's own folder is, whoever wrote the object.
        assert_eq!(puts(&mut store, &[b"a"]), written(a)[1..]);
        let parent = [above[0].clone()];
        assert_eq!(
            puts(&mut store, &[b"b"]),
            [&written(b)[..], &parent].concat()
        );
        let mut other = Store::new(&root).expect("another store");
        assert_eq!(
            puts(&mut other, &[b"a"]),
            [&written(a)[1..], &above].concat()
        );

        // A sync that fails settles nothing.
        std::fs::remove_dir_all(&root).expect("a removed store");
        let mut store = Store::new(&root).expect("a store");
        let folders = IndexSet::from([root.join("objects/sha256").join(a.0)]);
        assert_eq!(
            steps_of(|| store.sync_names(&folders)),
            [&written(a)[1..], &above].concat()
        );
        assert_eq!(
            store.settled,
            BTreeSet::from([root.clone()]),
            "the pad's folder is there"
        );

        // A batch syncs each folder once, at its end.
        let [[write_a, sync_a], [write_b, sync_b]] = [written(a), written(b)];
        let expected = [&[write_a, write_b, sync_a, sync_b][..], &above].concat();
        assert_eq!(puts(&mut store, &[b"a", b"b", b"a"]), expected);
    }

    #[test]
    fn a_name_in_a_folder_behind_a_link_is_synced_there() {
        let folder = tempfile::tempdir().expect("a folder");
        let mut store = Store::new(&folder.path().join("cas")).expect("a store");
        let elsewhere = folder.path().join("elsewhere");
        files::make_folders(&elsewhere).expect("a folder");
        files::make_folders(&store.above[0]).expect("a folder");
        let link = store.above[0].join("ca");
        std::os::unix::fs::symlink(&elsewhere, link).expect("a link");
        let steps = steps_of(|| _ = store.put(b"a").expect("a stored object"));
        assert_eq!(steps[1..3], ["sync ca", "sync elsewhere"]);
    }

    #[test]
    fn a_batch_that_fails_has_synced_what_it_stored() {
        let folder = tempfile::tempdir().expect("a folder");
        let mut store = Store::new(folder.path()).expect("a store");
        let stored = store.put(b"a").expect("a stored object");
        assert_eq!(stored.bytes_written, 1);
        assert_eq!(store.put(b"a").expect("the same object").bytes_written, 0);
        std::fs::write(&stored.path, b"damaged").expect("a damaged object");
        let steps = steps_of(|| {
            let mut batch = store.batch();
            batch.put(b"b").expect("a stored object");
            batch.put(b"a").expect_err("a damaged object");
        });
        assert!(steps.last().is_some_and(|step| step.starts_with("sync")));
    }
}
