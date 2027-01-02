//! Renames a batch of this computer's entries all at once or not at all.
//! Each entry first moves to a free temporary name in its own folder, then
//! to its new name, so swaps and shifted numbers work; no move replaces an
//! entry. When a step fails, every entry that moved goes back.

use std::path::PathBuf;

use anyhow::{Context as _, Result};

use super::copy::rename_noreplace;
use super::LocalFiles;
use crate::api::FileInfo;

/// One entry's way through the batch.
struct Step {
    from: PathBuf,
    parking: PathBuf,
    to: PathBuf,
    /// The new virtual path, for the entry's listing afterwards.
    path: String,
}

/// What a failed batch did: why it stopped, and the entries it could not
/// put back, which keep their temporary names.
#[derive(Debug)]
pub struct Stopped {
    pub reason: String,
    pub stranded: Vec<PathBuf>,
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.stranded.len() {
            0 => write!(formatter, "Nothing was renamed: {}", self.reason),
            count => write!(formatter, "Renaming stopped part way ({}), and {count} items could not go back to their names", self.reason),
        }
    }
}

impl std::error::Error for Stopped {}

impl LocalFiles {
    /// Gives each `(path, name)` its new name in its own folder, all or none.
    pub fn rename_many(&self, moves: &[(String, String)]) -> Result<Vec<FileInfo>> {
        let mut steps = Vec::with_capacity(moves.len());
        for (index, (path, name)) in moves.iter().enumerate() {
            super::validate_name(name)?;
            let (_, from) = self.resolve_entry(path)?;
            let metadata = std::fs::symlink_metadata(&from).with_context(|| format!("cannot inspect {path}"))?;
            self.ensure_mutable_target(&from, metadata.is_dir())?;
            let folder = from.parent().with_context(|| format!("{path} has no folder"))?.to_path_buf();
            let virtual_folder = super::parent_of_virtual(path);
            let parking = free_parking(&folder, index)?;
            steps.push(Step { to: folder.join(name), parking, from, path: format!("{virtual_folder}/{name}") });
        }
        run(&steps).map_err(anyhow::Error::new)?;
        steps
            .iter()
            .map(|step| {
                let (mount, _) = self.resolve_entry(&step.path)?;
                self.info_for_path(&mount, super::parent_of_virtual(&step.path), &step.to)
            })
            .collect()
    }
}

/// A name in `folder` nothing has, hidden, for an entry between its names.
fn free_parking(folder: &std::path::Path, index: usize) -> Result<PathBuf> {
    let mut random = [0u8; 6];
    getrandom::fill(&mut random).map_err(|error| anyhow::anyhow!("cannot pick a temporary name: {error}"))?;
    let name = format!(".boxbox-rename-{}-{index}-{}", std::process::id(), hex::encode(random));
    Ok(folder.join(name))
}

/// Moves every entry to its parking name, then to its new name. On a
/// failure, moves back what moved, newest first.
fn run(steps: &[Step]) -> Result<(), Stopped> {
    let mut parked = 0;
    for step in steps {
        if let Err(error) = rename_noreplace(&step.from, &step.parking) {
            let stranded = undo(&steps[..parked], 0);
            return Err(Stopped { reason: format!("{error:#}"), stranded });
        }
        parked += 1;
    }
    for (landed, step) in steps.iter().enumerate() {
        if let Err(error) = rename_noreplace(&step.parking, &step.to) {
            let stranded = undo(steps, landed);
            return Err(Stopped { reason: format!("{error:#}"), stranded });
        }
    }
    Ok(())
}

/// Puts entries back: the first `landed` from their new names to their
/// parking names, then every one of `steps` to its old name. Returns where
/// the entries that could not go back are now.
fn undo(steps: &[Step], landed: usize) -> Vec<PathBuf> {
    let mut stranded = Vec::new();
    let mut unparked: Vec<bool> = vec![true; steps.len()];
    for (index, step) in steps[..landed].iter().enumerate().rev() {
        if rename_noreplace(&step.to, &step.parking).is_err() {
            unparked[index] = false;
            stranded.push(step.to.clone());
        }
    }
    for (index, step) in steps.iter().enumerate().rev() {
        if unparked[index] && rename_noreplace(&step.parking, &step.from).is_err() {
            stranded.push(step.parking.clone());
        }
    }
    stranded
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str, files: &[(&str, &str)]) -> (Self, LocalFiles) {
            let root = std::env::temp_dir().join(format!("boxbox-rename-many-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            for (file, body) in files {
                fs::write(root.join(file), body).unwrap();
            }
            let local = LocalFiles::with_root(root.clone()).unwrap();
            (Self(root), local)
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn moves(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(from, to)| (format!("home/{from}"), to.to_string())).collect()
    }

    #[test]
    fn names_swap_and_shift() {
        let (fixture, local) = Fixture::new("swap", &[("a.txt", "A"), ("b.txt", "B"), ("1.jpg", "one"), ("2.jpg", "two")]);
        let renamed = local.rename_many(&moves(&[("a.txt", "b.txt"), ("b.txt", "a.txt"), ("1.jpg", "2.jpg"), ("2.jpg", "3.jpg")])).unwrap();
        assert_eq!((fixture.read("a.txt").unwrap(), fixture.read("b.txt").unwrap()), ("B".into(), "A".into()));
        assert_eq!((fixture.read("2.jpg").unwrap(), fixture.read("3.jpg").unwrap()), ("one".into(), "two".into()));
        assert_eq!(fixture.names(), ["2.jpg", "3.jpg", "a.txt", "b.txt"], "no temporary names are left");
        assert_eq!(renamed.iter().map(|item| item.path.as_str()).collect::<Vec<_>>(), ["home/b.txt", "home/a.txt", "home/2.jpg", "home/3.jpg"]);
    }

    #[test]
    fn a_taken_name_puts_everything_back() {
        let (fixture, local) = Fixture::new("rollback", &[("a.txt", "A"), ("b.txt", "B"), ("keep.txt", "K")]);
        let error = local.rename_many(&moves(&[("a.txt", "new-a.txt"), ("b.txt", "keep.txt")])).unwrap_err();
        let stopped = error.downcast_ref::<Stopped>().expect("a stopped batch");
        assert!(stopped.stranded.is_empty());
        assert_eq!(fixture.names(), ["a.txt", "b.txt", "keep.txt"]);
        assert_eq!((fixture.read("a.txt").unwrap(), fixture.read("keep.txt").unwrap()), ("A".into(), "K".into()));
    }

    #[test]
    fn a_missing_item_or_bad_name_changes_nothing() {
        let (fixture, local) = Fixture::new("missing", &[("a.txt", "A")]);
        assert!(local.rename_many(&moves(&[("a.txt", "b.txt"), ("gone.txt", "c.txt")])).is_err());
        assert!(local.rename_many(&moves(&[("a.txt", "x/y")])).is_err());
        assert_eq!(fixture.names(), ["a.txt"]);
    }
}
