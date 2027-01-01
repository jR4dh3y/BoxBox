//! Progress and cancellation for a file transfer. A transfer runs start to
//! finish on one background thread, so it sets a scope for that thread and the
//! copy loop reports bytes into it and stops when it is cancelled, without
//! threading a handle through every provider call. The UI reads the counters.

use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::{bail, Result};

#[derive(Clone, Default)]
pub struct Progress {
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    /// Bytes of items whose size is known only as they arrive, such as a
    /// Google Doc converted on the way, once the first of them was asked for.
    so_far: Arc<AtomicU64>,
    arriving: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

/// How far a transfer has got, as far as it can say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Nothing measured or arrived yet.
    Starting,
    /// Only items of unknown size so far: how many of their bytes arrived.
    SoFar(u64),
    /// `done` of the `total` bytes known ahead, and the bytes so far of
    /// items whose size is not, once one was asked for.
    Measured { done: u64, total: u64, so_far: Option<u64> },
}

impl Reading {
    pub fn new(done: u64, total: u64, so_far: Option<u64>) -> Self {
        match (total, so_far) {
            (0, None) => Reading::Starting,
            (0, Some(so_far)) => Reading::SoFar(so_far),
            (total, so_far) => Reading::Measured { done, total, so_far },
        }
    }

    /// The share of the known bytes done, 0 to 100. Below 100 once part of
    /// the transfer has no known size, since that part may still be arriving.
    pub fn percent(self) -> Option<f64> {
        let Reading::Measured { done, total, so_far } = self else { return None };
        let most = if so_far.is_some() { 99. } else { 100. };
        Some((done as f64 / total as f64 * 100.).min(most))
    }
}

impl Progress {
    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }

    /// Zero until the sources are measured.
    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }

    /// Bytes of items whose size was not known ahead, once one was asked
    /// for; they are in neither of the others.
    pub fn so_far(&self) -> Option<u64> {
        self.arriving.load(Ordering::Relaxed).then(|| self.so_far.load(Ordering::Relaxed))
    }

    pub fn reading(&self) -> Reading {
        Reading::new(self.done(), self.total(), self.so_far())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Runs `work` with this progress as the thread's current transfer.
    pub fn scope<T>(&self, work: impl FnOnce() -> T) -> T {
        CURRENT.with(|current| *current.borrow_mut() = Some(self.clone()));
        let result = work();
        CURRENT.with(|current| *current.borrow_mut() = None);
        result
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Progress>> = const { RefCell::new(None) };
    /// Set while a leg of a transfer runs that another leg already counts.
    static UNCOUNTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn with_current(apply: impl FnOnce(&Progress)) {
    CURRENT.with(|current| {
        if let Some(progress) = current.borrow().as_ref() {
            apply(progress);
        }
    });
}

/// Counts copied bytes towards the current transfer.
pub fn advance(bytes: u64) {
    if UNCOUNTED.get() {
        return;
    }
    with_current(|progress| {
        progress.done.fetch_add(bytes, Ordering::Relaxed);
    });
}

/// Notes that an item whose size is not known ahead is asked for, so the
/// share known ahead stops reading as the whole. Not on a leg another one
/// counts (`uncounted`), where `arrived` adds to the total.
pub fn arriving() {
    if !UNCOUNTED.get() {
        with_current(|progress| progress.arriving.store(true, Ordering::Relaxed));
    }
}

/// Counts bytes of an item whose size was not known ahead as they arrive.
/// On a leg another one counts, they join the total that leg counts against.
pub fn arrived(bytes: u64) {
    let counted = !UNCOUNTED.get();
    with_current(|progress| {
        let counter = if counted { &progress.so_far } else { &progress.total };
        counter.fetch_add(bytes, Ordering::Relaxed);
    });
}

/// Rolls back byte accounting when an attempt fails and can start over.
pub fn attempt<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    let mut before = (0, 0, None);
    with_current(|progress| before = (progress.done(), progress.total(), progress.so_far()));
    let result = work();
    if result.is_err() {
        with_current(|progress| {
            progress.done.store(before.0, Ordering::Relaxed);
            progress.total.store(before.1, Ordering::Relaxed);
            progress.so_far.store(before.2.unwrap_or(0), Ordering::Relaxed);
            progress.arriving.store(before.2.is_some(), Ordering::Relaxed);
        });
    }
    result
}

/// Runs `work` without counting its bytes, still cancellable. A file staged
/// through this computer moves twice, and only one of the two may count.
pub fn uncounted<T>(work: impl FnOnce() -> T) -> T {
    let outer = UNCOUNTED.replace(true);
    let result = work();
    UNCOUNTED.set(outer);
    result
}

/// Adds bytes the transfer will copy, for items `measure` cannot reach, such as a server's.
pub fn add_total(bytes: u64) {
    with_current(|progress| {
        progress.total.fetch_add(bytes, Ordering::Relaxed);
    });
}

/// Fails once the current transfer is cancelled; copy loops call it between chunks.
pub fn check() -> Result<()> {
    let mut cancelled = false;
    with_current(|progress| cancelled = progress.is_cancelled());
    if cancelled {
        bail!("Cancelled");
    }
    Ok(())
}

/// Adds the size of everything under `path` (without following links) to the total.
pub fn measure(path: &Path) {
    let mut bytes = 0u64;
    let mut pending = vec![path.to_path_buf()];
    while let Some(path) = pending.pop() {
        let Ok(metadata) = std::fs::symlink_metadata(&path) else { continue };
        if metadata.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&path) {
                pending.extend(entries.flatten().map(|entry| entry.path()));
            }
        } else if metadata.is_file() {
            bytes += metadata.len();
        }
    }
    with_current(|progress| {
        progress.total.fetch_add(bytes, Ordering::Relaxed);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_counts_and_cancels_only_its_own_thread() {
        let progress = Progress::default();
        progress.scope(|| {
            advance(10);
            assert!(check().is_ok());
            progress.cancel();
            assert!(check().is_err());
        });
        advance(5);
        assert!(check().is_ok());
        assert_eq!(progress.done(), 10);
    }

    #[test]
    fn an_uncounted_leg_adds_nothing_but_still_cancels() {
        let progress = Progress::default();
        progress.scope(|| {
            add_total(8);
            uncounted(|| {
                advance(8);
                progress.cancel();
                assert!(check().is_err());
            });
            advance(8);
        });
        assert_eq!((progress.done(), progress.total()), (8, 8));
    }

    #[test]
    fn an_attempt_rolls_back_bytes_when_it_fails() {
        let progress = Progress::default();
        progress.scope(|| {
            add_total(10);
            advance(3);
            let failed: Result<()> = attempt(|| {
                add_total(5);
                advance(4);
                bail!("network cut")
            });
            assert!(failed.is_err());
            assert_eq!((progress.done(), progress.total()), (3, 10));
            let succeeded = attempt(|| {
                advance(7);
                Ok(())
            });
            assert!(succeeded.is_ok());
        });
        assert_eq!((progress.done(), progress.total()), (10, 10));
    }

    #[test]
    fn bytes_of_unknown_size_never_read_as_finished() {
        let progress = Progress::default();
        progress.scope(|| {
            // 10 bytes known ahead, all copied, before a conversion is asked for.
            add_total(10);
            advance(10);
            assert_eq!(progress.reading().percent(), Some(100.));
            let failed: Result<()> = attempt(|| {
                arriving();
                arrived(5);
                bail!("cut")
            });
            assert!(failed.is_err());
            assert_eq!(progress.reading(), Reading::Measured { done: 10, total: 10, so_far: None }, "rolled back with its attempt");
            arriving();
            assert_eq!(progress.reading().percent(), Some(99.), "asked for, it may take a while to start arriving");
            arrived(3);
            assert_eq!(progress.reading(), Reading::Measured { done: 10, total: 10, so_far: Some(3) });
            // On a leg another counts, part of the total that leg counts against.
            uncounted(|| arrived(4));
            assert_eq!(progress.reading(), Reading::Measured { done: 10, total: 14, so_far: Some(3) });
        });
        let alone = Progress::default();
        alone.scope(|| {
            assert_eq!(alone.reading(), Reading::Starting);
            uncounted(arriving);
            assert_eq!(alone.reading(), Reading::Starting, "the counted leg says");
            arriving();
            arrived(3);
            assert_eq!((alone.reading(), alone.reading().percent()), (Reading::SoFar(3), None));
        });
        assert_eq!(Reading::new(5, 10, None).percent(), Some(50.));
    }
}
