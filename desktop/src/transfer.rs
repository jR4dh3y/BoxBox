//! A copy or move of items into a folder, run on its own thread, that asks as
//! it goes, as Thunar and Nautilus do: a name already taken (Skip, Rename,
//! Replace, or Merge for two folders), an item that failed (Retry or Skip),
//! a shortcut to a folder (Skip or Copy the folder), an item that gives no
//! bytes (Skip), and too little space before it starts. A remembered "Apply
//! to all" answers the rest of the same kind. Names are made valid on FAT
//! and exFAT drives. Items arrive under their representation's name, so a
//! Google Doc lands as `Report.docx`. Into Google Drive, where names can
//! meet, Rename is Keep both and keeps the name, and Replace uploads a new
//! version of the file there.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::{bail, Context as _, Result};

use crate::api::{Api, FileInfo, Form, Purpose, Replace, Version};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Move,
}

/// What is already there, or what is coming, for the conflict dialog.
#[derive(Clone, Debug)]
pub struct Side {
    pub is_dir: bool,
    /// Unknown for a file its provider converts on the way.
    pub size: Option<u64>,
    pub mod_time: Option<i64>,
}

impl Side {
    fn of(item: &FileInfo) -> Self {
        Self { is_dir: item.is_dir, size: Some(item.size), mod_time: item.mod_time }
    }
}

/// What Rename (Keep both) does where a name is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeepBoth {
    /// The copy takes this free name.
    Rename(String),
    /// The copy keeps the name, beside the item there, as Google Drive allows.
    SameName,
}

#[derive(Clone, Debug)]
pub enum Question {
    /// `name` is taken in the folder at virtual path `parent`. `replace` is
    /// what Replace does, when it is offered.
    Conflict { name: String, parent: String, existing: Side, incoming: Side, keep_both: KeepBoth, replace: Option<Replace> },
    Failed { name: String, error: String },
    /// `name` is a shortcut to a folder, named `target` once known; copying
    /// it copies that folder.
    Shortcut { name: String, target: Option<String> },
    /// `name` cannot be copied, for a reason a retry does not change.
    Unavailable { name: String, reason: String },
    /// The items need `needed` bytes and the destination has `free`.
    NoSpace { needed: u64, free: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Skip,
    Rename,
    Replace,
    Merge,
    Retry,
    /// Copy the folder a shortcut leads to.
    Follow,
    /// Go on despite too little space.
    Continue,
    Cancel,
}

/// Asks the user and waits; the bool is "Apply to all", offered when `more` is set.
pub type Ask<'a> = dyn Fn(Question, bool) -> (Answer, bool) + 'a;

/// The most folders a walk goes down from an item it copies. Google Drive
/// nests folders at most 100 deep, but a chain of its folder shortcuts, a
/// bucket's key prefixes or a hostile server can go on for ever, and each
/// level is a few calls on the transfer thread's stack and a listing held.
const MAX_DEPTH: usize = 256;

pub struct Job {
    pub mode: Mode,
    pub items: Vec<(Arc<Api>, FileInfo)>,
    pub destination: Arc<Api>,
    pub parent: String,
}

/// What a run did, for the notice and the refresh.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub done: usize,
    pub skipped: usize,
    /// Folders a move kept, by name, because items arrived in them while it ran.
    pub kept: Vec<String>,
}

/// A move copied an item, then found its original changed, or another item
/// at its path, so it kept the original.
#[derive(Debug)]
struct ChangedMeanwhile(String);

impl std::fmt::Display for ChangedMeanwhile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "“{}” changed while BoxBox was moving it, so the original was kept. The copy may be out of date.", self.0)
    }
}

impl std::error::Error for ChangedMeanwhile {}

/// How `transfer_one` left an item.
enum Moved {
    Whole,
    /// A folder whose rename would cross filesystems. It is walked instead,
    /// so only what was copied leaves.
    Walk,
}

/// Adds the job's bytes to the current progress before it runs. A server's
/// folders are measured as the transfer walks them, and bytes that stay on
/// one provider are not counted, since nothing reports them.
pub fn measure(job: &Job) {
    for (api, item) in &job.items {
        match api.local_path(&item.path) {
            Ok(Some(path)) => crate::progress::measure(&path),
            _ if !item.is_dir && !same_provider(api, &job.destination) => crate::progress::add_total(item.size),
            _ => {}
        }
    }
}

pub fn run(job: &Job, ask: &Ask) -> Result<Outcome> {
    let mut run = Run { job, ask, policy: Policy::default(), outcome: Outcome::default(), fat: false, walking: Vec::new() };
    if let Ok(Some(folder)) = job.destination.local_path(&job.parent) {
        run.fat = is_fat(&folder);
        run.check_space(&folder)?;
    }
    let count = job.items.len();
    for (index, (source, item)) in job.items.iter().enumerate() {
        crate::progress::check()?;
        run.put(source, item, None, &job.parent, index + 1 < count)?;
    }
    Ok(run.outcome)
}

/// What `copy_out` put in its folder.
#[derive(Debug)]
pub struct CopiedOut {
    /// What landed in the folder, if anything did.
    pub path: Option<PathBuf>,
    /// Shortcuts to folders and items that give no bytes, by name.
    pub left_out: Vec<String>,
}

/// Copies `item` into `folder` on this computer for another app, as a drag
/// out of the window does. Nobody is there to ask, so shortcuts to folders
/// and items that give no bytes are left out, names that meet inside a
/// folder are both kept, and an item that fails fails the copy.
pub fn copy_out(source: &Arc<Api>, item: &FileInfo, folder: &Path) -> Result<CopiedOut> {
    let destination = Arc::new(Api::local_with_root(folder.to_path_buf())?);
    let job = Job { mode: Mode::Copy, items: vec![(source.clone(), item.clone())], destination, parent: "home".into() };
    let left_out = std::cell::RefCell::new(Vec::new());
    let failure = std::cell::RefCell::new(None);
    let answer = |question: Question, _| match question {
        Question::Conflict { .. } => (Answer::Rename, true),
        // Each is asked about, so each is named.
        Question::Shortcut { name, .. } | Question::Unavailable { name, .. } => {
            left_out.borrow_mut().push(name);
            (Answer::Skip, false)
        }
        // A folder that arrived without it would pass for a whole copy.
        Question::Failed { name, error } => {
            *failure.borrow_mut() = Some(anyhow::anyhow!("“{name}” could not be copied: {error}"));
            (Answer::Cancel, false)
        }
        Question::NoSpace { needed, free } => {
            let (needed, free) = (crate::format::file_size(needed), crate::format::file_size(free));
            *failure.borrow_mut() = Some(anyhow::anyhow!("There is not enough free space: it needs {needed}, and {free} is free."));
            (Answer::Cancel, false)
        }
    };
    let ran = run(&job, &answer);
    if let Some(error) = failure.into_inner() {
        return Err(error);
    }
    ran?;
    Ok(CopiedOut { path: fs::read_dir(folder)?.flatten().map(|entry| entry.path()).next(), left_out: left_out.into_inner() })
}

/// Answers kept by "Apply to all", one per kind of question.
#[derive(Default)]
struct Policy {
    file_conflict: Option<Answer>,
    folder_conflict: Option<Answer>,
    failure: Option<Answer>,
    shortcut: Option<Answer>,
    unavailable: Option<Answer>,
}

struct Run<'a> {
    job: &'a Job,
    ask: &'a Ask<'a>,
    policy: Policy,
    outcome: Outcome,
    /// The destination is FAT or exFAT, so names lose what those refuse.
    fat: bool,
    /// Each folder this copy has entered and not left, outermost first, by
    /// what names it where the provider can say: one met again is a circle
    /// of shortcuts. The folders above a chosen item do not count, so a
    /// chosen shortcut to one of them copies it.
    walking: Vec<Option<String>>,
}

/// A folder the walk must descend into once `put_step`'s own stack frame returns.
enum Descend {
    Walk { item: FileInfo, name: String },
    Merge { item: FileInfo, target: String },
}

impl Run<'_> {
    fn dest(&self) -> &Arc<Api> {
        &self.job.destination
    }

    /// Warns before starting when the items cannot fit. A move within one
    /// filesystem takes no space.
    fn check_space(&mut self, folder: &Path) -> Result<()> {
        let Some(free) = free_space(folder) else { return Ok(()) };
        let mut needed = 0;
        for (source, item) in &self.job.items {
            let local = source.local_path(&item.path).ok().flatten();
            if self.job.mode == Mode::Move && local.as_deref().is_some_and(|path| same_device(path, folder)) {
                continue;
            }
            needed += match (&local, item.is_dir) {
                (Some(path), true) => tree_size(path),
                _ => item.size,
            };
        }
        if needed <= free {
            return Ok(());
        }
        match (self.ask)(Question::NoSpace { needed, free }, false).0 {
            Answer::Continue => Ok(()),
            _ => bail!("Cancelled"),
        }
    }

    /// Puts `item` into `parent` on the destination, asking about a taken name.
    /// `listed` is the version its folder's listing saw, where the source names one.
    /// `more` is whether items of this kind may follow, so "Apply to all" helps.
    fn put(&mut self, source: &Arc<Api>, item: &FileInfo, listed: Option<Version>, parent: &str, more: bool) -> Result<()> {
        let Some(next) = self.put_step(source, item, listed, parent, more)? else { return Ok(()) };
        match next.as_ref() {
            Descend::Walk { item, name } => self.walk_into(source, item, parent, name),
            Descend::Merge { item, target } => self.merge_into(source, item, target),
        }
    }

    /// Runs the non-recursive part of `put` in its own stack frame so its locals
    /// are freed before descending into a subfolder.
    #[inline(never)]
    fn put_step(&mut self, source: &Arc<Api>, item: &FileInfo, listed: Option<Version>, parent: &str, more: bool) -> Result<Option<Box<Descend>>> {
        let Some(item) = self.through_shortcut(source, item, more)? else { return Ok(None) };
        let representation = source.representation(&item, Purpose::Copy);
        if let Some(unavailable) = representation.unavailable() {
            self.leave_out(&item.name, unavailable.to_string(), more)?;
            return Ok(None);
        }
        if item.is_dir && self.leads_back(source, &item) {
            let reason = "It leads back into a folder this copy is already in, so copying it would go round in a circle.";
            self.leave_out(&item.name, reason.into(), more)?;
            return Ok(None);
        }
        if item.is_dir && self.walking.len() >= MAX_DEPTH {
            self.leave_out(&item.name, format!("It is nested too deeply to copy, more than {MAX_DEPTH} folders down."), more)?;
            return Ok(None);
        }
        let converted = representation.form == Form::Export;
        let mut name = if self.fat { fat_safe(&representation.name) } else { representation.name };
        let same = same_provider(source, self.dest());
        // Before anything is replaced or copied; a folder link is pasted as a link.
        if item.is_dir && !is_link(source, &item.path) && self.goes_into_itself(source, &item, parent)? {
            return Ok(None);
        }
        // A move to another provider copies, then removes only what it copied.
        let copies_to_move = self.job.mode == Mode::Move && !same;
        if (self.fat || copies_to_move) && item.is_dir && !self.attempt(&item.name, || require_real_folder(source, &item.path))? {
            return Ok(None);
        }
        let job = self.job;
        // Google Drive is asked by name, so a failed question is retried or skipped rather than missed.
        let Some(existing) = self.attempt_value(&item.name, || job.destination.existing(parent, &name, item.is_dir))? else { return Ok(None) };
        let mut over = None;
        if let Some(existing) = existing {
            let itself = (same && (existing.path == item.path || same_local_file(source, &item.path, &existing.path))) || same_object(source, &item.path, self.dest(), &existing.path);
            // Moved to where it already is, perhaps by another path or another saved bucket: nothing to do.
            if itself && self.job.mode == Mode::Move {
                return Ok(None);
            }
            // A copy pasted where its original is: Nautilus names it, without asking.
            let answer = if itself {
                Answer::Rename
            } else {
                self.conflict(&item, converted, &existing, parent, &name, more)?
            };
            match answer {
                Answer::Skip => {
                    self.outcome.skipped += 1;
                    return Ok(None);
                }
                // Where a folder can hold two of a name, Keep both adds a second item with it.
                Answer::Rename if self.dest().capabilities().duplicate_names => {}
                Answer::Rename => name = self.free_name(parent, &name)?,
                Answer::Replace if self.dest().capabilities().replace == Replace::NewVersion => over = Some(existing),
                Answer::Replace => {
                    // Replacing `A` with `A/A` would delete the item before it is copied.
                    let holds = (same && contains(source, &existing.path, &item.path)) || object_within(source, &item.path, self.dest(), &existing.path);
                    let replace = || {
                        anyhow::ensure!(!holds, "“{name}” is inside the folder it would replace");
                        job.destination.delete(&existing.path, true)
                    };
                    if !self.attempt(&item.name, replace)? {
                        return Ok(None);
                    }
                }
                Answer::Merge => {
                    if self.goes_into_itself(source, &item, &existing.path)? {
                        return Ok(None);
                    }
                    return Ok(Some(Box::new(Descend::Merge { item, target: existing.path })));
                }
                _ => bail!("Cancelled"),
            }
        }
        // FAT needs every name inside checked too, a provider whose names can
        // meet needs each one asked about when they leave it, and a move by
        // copying must not remove what arrived during it, so folders are
        // walked there; inside one bucket the provider moves every key, even
        // those no path names. Into a provider whose names can meet, each
        // item is also its own step: Retry repeats a file, and the folder is
        // made once.
        let names_meet = !same && !job.destination.capabilities().unique_names;
        if item.is_dir && (self.fat || (!same && !source.capabilities().unique_names) || names_meet || copies_to_move) {
            return Ok(Some(Box::new(Descend::Walk { item, name })));
        }
        let fat = self.fat;
        let landing = match &over {
            Some(existing) => Landing::Over(existing),
            None => Landing::In(parent),
        };
        // A retry reads the file as it is then, not as it was listed.
        let listed = std::cell::Cell::new(listed);
        match self.attempt_value(&item.name, || Self::transfer_one(job, fat, source, &item, &name, landing, listed.take()))? {
            Some(Moved::Whole) => self.outcome.done += 1,
            Some(Moved::Walk) => return Ok(Some(Box::new(Descend::Walk { item, name }))),
            None => {}
        }
        Ok(None)
    }

    /// Makes the folder `name` in `parent` and puts `item`'s contents in it one by one.
    fn walk_into(&mut self, source: &Arc<Api>, item: &FileInfo, parent: &str, name: &str) -> Result<()> {
        let Some((target, model)) = self.create_walk_dir(source, item, parent, name)? else { return Ok(()) };
        self.merge_into(source, item, &target)?;
        if let Some(permissions) = model {
            self.apply_walk_permissions(item, &target, permissions)?;
        }
        Ok(())
    }

    #[inline(never)]
    fn create_walk_dir(&mut self, source: &Arc<Api>, item: &FileInfo, parent: &str, name: &str) -> Result<Option<(String, Option<std::fs::Permissions>)>> {
        // A folder of this computer copied to another of its filesystems keeps
        // its permissions, and only this user can open the copy until its
        // contents are in, as `cp -a` and Nautilus do. FAT keeps none, and
        // Windows keeps its own behaviour.
        let model = if cfg!(unix) && !self.fat && self.dest().is_local() { source.permissions(&item.path) } else { None };
        let destination = self.job.destination.clone();
        // Nothing is made for a folder whose listing leaves a name out.
        let Some(made) = self.attempt_value(&item.name, || {
            whole_listing(source, item)?;
            match model {
                Some(_) => destination.create_private_directory(parent, name),
                None => destination.create_directory(parent, name),
            }
        })? else { return Ok(None) };
        Ok(Some((made_path(&destination, parent, name, made), model)))
    }

    #[inline(never)]
    fn apply_walk_permissions(&mut self, item: &FileInfo, target: &str, permissions: std::fs::Permissions) -> Result<()> {
        let destination = self.job.destination.clone();
        self.attempt(&item.name, || destination.set_permissions(target, permissions.clone()))?;
        Ok(())
    }

    /// What a shortcut stands for: its target, fetched by ID, under the
    /// shortcut's name. One to a folder is copied only when the user says
    /// so; `None` when it is left out.
    fn through_shortcut(&mut self, source: &Arc<Api>, item: &FileInfo, more: bool) -> Result<Option<FileInfo>> {
        let Some(shortcut) = source.shortcut(&item.path) else { return Ok(Some(item.clone())) };
        if shortcut.folder {
            let answer = match self.policy.shortcut {
                Some(answer) => answer,
                None => {
                    let (answer, all) = (self.ask)(Question::Shortcut { name: item.name.clone(), target: shortcut.target }, more);
                    if all {
                        self.policy.shortcut = Some(answer);
                    }
                    answer
                }
            };
            match answer {
                Answer::Follow => {}
                Answer::Skip => {
                    self.outcome.skipped += 1;
                    return Ok(None);
                }
                _ => bail!("Cancelled"),
            }
        }
        let resolved = self.attempt_value(&item.name, || source.resolve(item))?;
        // The total counted the shortcut's own size; its target's bytes are what arrive.
        if let Some(target) = resolved.as_ref().filter(|target| !target.is_dir && !same_provider(source, self.dest())) {
            crate::progress::add_total(target.size.saturating_sub(item.size));
        }
        Ok(resolved)
    }

    /// Whether walking the folder `item` would enter one this walk is already in.
    fn leads_back(&self, source: &Api, item: &FileInfo) -> bool {
        source.folder_identity(&item.path).is_some_and(|identity| self.walking.contains(&Some(identity)))
    }

    /// Says why `name` is left out, unless "Apply to all" already did.
    fn leave_out(&mut self, name: &str, reason: String, more: bool) -> Result<()> {
        let answer = match self.policy.unavailable {
            Some(answer) => answer,
            None => {
                let (answer, all) = (self.ask)(Question::Unavailable { name: name.to_string(), reason }, more);
                if all && answer == Answer::Skip {
                    self.policy.unavailable = Some(answer);
                }
                answer
            }
        };
        match answer {
            Answer::Skip => {
                self.outcome.skipped += 1;
                Ok(())
            }
            _ => bail!("Cancelled"),
        }
    }

    /// Whether `item` would go into `parent`, itself or inside it, which reports
    /// it as the item's failure.
    fn goes_into_itself(&mut self, source: &Arc<Api>, item: &FileInfo, parent: &str) -> Result<bool> {
        let inside = (same_provider(source, self.dest()) && within(source, &item.path, parent)) || object_within(self.dest(), parent, source, &item.path);
        if !inside {
            return Ok(false);
        }
        let into_itself = || anyhow::bail!("“{}” cannot go inside itself", item.name);
        self.attempt(&item.name, into_itself)?;
        Ok(true)
    }

    /// Two folders become one: each item goes inside, asking again where names meet.
    fn merge_into(&mut self, source: &Arc<Api>, item: &FileInfo, target: &str) -> Result<()> {
        let Some(children) = self.list_merge_children(source, item, target)? else { return Ok(()) };
        let depth = self.walking.len();
        self.walking.push(source.folder_identity(&item.path));
        for (child, listed) in &children {
            crate::progress::check()?;
            self.put(source, child, listed.clone(), target, true)?;
        }
        self.walking.truncate(depth);
        // A moved folder is gone once everything left it, and only then: a
        // skipped item keeps it, and so does one that arrived during the move.
        if self.job.mode == Mode::Move && !self.finish_moved_folder(source, item, &children)? {
            return Ok(());
        }
        self.outcome.done += 1;
        Ok(())
    }

    #[inline(never)]
    fn list_merge_children(&mut self, source: &Arc<Api>, item: &FileInfo, target: &str) -> Result<Option<Vec<(FileInfo, Option<Version>)>>> {
        let destination = self.job.destination.clone();
        let Some(children) = self.attempt_value(&item.name, || {
            require_real_folder(source, &item.path)?;
            require_real_folder(&destination, target)?;
            whole_listing(source, item)?;
            source.list_versions(&item.path)
        })? else { return Ok(None) };
        // Bytes are counted only when they cross to another provider.
        if !source.is_local() && !same_provider(source, &destination) {
            crate::progress::add_total(children.iter().filter(|(child, _)| !child.is_dir).map(|(child, _)| child.size).sum());
        }
        Ok(Some(children))
    }

    #[inline(never)]
    fn finish_moved_folder(&mut self, source: &Arc<Api>, item: &FileInfo, children: &[(FileInfo, Option<Version>)]) -> Result<bool> {
        crate::progress::check()?;
        let Some(left) = self.attempt_value(&item.name, || {
            require_real_folder(source, &item.path)?;
            let left: Vec<String> = match source.entry_path(&item.path)? {
                Some(path) => fs::read_dir(path)?.map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned())).collect::<std::io::Result<_>>()?,
                None => source.list(&item.path)?.into_iter().map(|child| child.name).collect(),
            };
            if left.is_empty() {
                source.remove_empty_directory(&item.path)?;
            }
            Ok(left)
        })? else { return Ok(false) };
        let listed: HashSet<&str> = children.iter().map(|(child, _)| child.name.as_str()).collect();
        if left.iter().any(|name| !listed.contains(name.as_str())) {
            self.outcome.kept.push(item.name.clone());
        }
        Ok(true)
    }

    fn conflict(&mut self, item: &FileInfo, converted: bool, existing: &FileInfo, parent: &str, name: &str, more: bool) -> Result<Answer> {
        let folders = item.is_dir && existing.is_dir;
        let capabilities = self.dest().capabilities();
        let replace = self.dest().replaceable(existing).then_some(capabilities.replace);
        let remembered = if folders { self.policy.folder_conflict } else { self.policy.file_conflict };
        // A Replace kept for the rest asks again where Replace is not offered.
        if let Some(answer) = remembered.filter(|answer| *answer != Answer::Replace || replace.is_some()) {
            return Ok(answer);
        }
        let keep_both = match capabilities.duplicate_names {
            false => KeepBoth::Rename(self.free_name(parent, name)?),
            true => KeepBoth::SameName,
        };
        let question = Question::Conflict {
            name: name.to_string(),
            parent: parent.to_string(),
            existing: Side::of(existing),
            incoming: Side { size: (!converted).then_some(item.size), ..Side::of(item) },
            keep_both,
            replace,
        };
        let (mut answer, all) = (self.ask)(question, more);
        // Merge only joins two folders; for anything else it means Replace.
        if answer == Answer::Merge && !folders {
            answer = Answer::Replace;
        }
        if all {
            match folders {
                true => self.policy.folder_conflict = Some(answer),
                false => self.policy.file_conflict = Some(answer),
            }
        }
        Ok(answer)
    }

    /// Runs `step` until it works, or the user skips it (`false`) or cancels.
    fn attempt(&mut self, name: &str, step: impl Fn() -> Result<()>) -> Result<bool> {
        Ok(self.attempt_value(name, step)?.is_some())
    }

    fn attempt_value<T>(&mut self, name: &str, step: impl Fn() -> Result<T>) -> Result<Option<T>> {
        loop {
            let error = match crate::progress::attempt(&step) {
                Ok(value) => return Ok(Some(value)),
                Err(error) => error,
            };
            crate::progress::check()?;
            // A sign-in that ended stops the whole transfer: every item would fail.
            if crate::api::stopped(&error) {
                return Err(error);
            }
            // A provider's refusal that a retry does not change only asks to skip.
            if let Some(unavailable) = crate::api::unavailable(&error) {
                self.leave_out(name, unavailable.to_string(), true)?;
                return Ok(None);
            }
            // The copy is made and the original stays; a retry cannot change that.
            if let Some(changed) = error.chain().find_map(|cause| cause.downcast_ref::<ChangedMeanwhile>()) {
                self.leave_out(name, changed.to_string(), true)?;
                return Ok(None);
            }
            let answer = match self.policy.failure {
                Some(answer) => answer,
                None => {
                    let (answer, all) = (self.ask)(Question::Failed { name: name.to_string(), error: format!("{error:#}") }, true);
                    if all && answer == Answer::Skip {
                        self.policy.failure = Some(answer);
                    }
                    answer
                }
            };
            match answer {
                Answer::Retry => continue,
                Answer::Skip => {
                    self.outcome.skipped += 1;
                    return Ok(None);
                }
                _ => bail!("Cancelled"),
            }
        }
    }

    /// One item, as `name`, where `landing` says. A file moved from a
    /// provider that tells versions apart reads the version `listed`, or
    /// the one there now.
    fn transfer_one(job: &Job, fat: bool, source: &Arc<Api>, item: &FileInfo, name: &str, landing: Landing<'_>, listed: Option<Version>) -> Result<Moved> {
        let dest = &job.destination;
        if same_provider(source, dest) {
            let Landing::In(parent) = landing else { bail!("a new version comes only from another provider") };
            let target = join(parent, name);
            return match job.mode {
                Mode::Copy => dest.copy(&item.path, &target).map(|_| Moved::Whole).with_context(|| format!("cannot copy {}", item.name)),
                Mode::Move => match dest.rename(&item.path, &target) {
                    Ok(_) => Ok(Moved::Whole),
                    // Another filesystem on the same provider, such as a USB drive.
                    Err(error) if crosses_devices(&error) && item.is_dir && !is_link(source, &item.path) => Ok(Moved::Walk),
                    Err(error) if crosses_devices(&error) => {
                        let copy = || dest.copy(&item.path, &target).with_context(|| format!("cannot copy {}", item.name));
                        move_by_copy(source, item, copy, || dest.delete(&item.path, true).with_context(|| format!("cannot remove the original {}", item.name)))?;
                        Ok(Moved::Whole)
                    }
                    Err(error) => Err(error).with_context(|| format!("cannot move {}", item.name)),
                },
            };
        }
        // A folder moved to another provider is walked (`put`), so only a file gets here to be removed.
        anyhow::ensure!(job.mode == Mode::Copy || !item.is_dir, "{} is a folder, which a move walks", item.name);
        let read = match (job.mode, listed) {
            (Mode::Copy, _) => None,
            (Mode::Move, Some(version)) => Some(version),
            (Mode::Move, None) => source.version(&item.path).with_context(|| format!("cannot download {}", item.name))?,
        };
        let copy = || Self::between_providers(job, fat, source, item, name, landing, read.as_ref());
        match job.mode {
            Mode::Copy => copy()?,
            // Across providers a move is a copy, then the original goes: to
            // local Trash when leaving this computer, else via version-checked
            // delete while it is still the item or version read. A copy into
            // Google Drive is done only once Drive confirmed its size and MD5.
            Mode::Move => move_by_copy(source, item, copy, || match source.is_local() && source.capabilities().trash {
                true => source.move_to_trash(&item.path).map(drop).with_context(|| format!("cannot move {} to Trash", item.name)),
                false => source.delete_original(&item.path, read.as_ref()).with_context(|| format!("cannot delete {}", item.name)),
            })?,
        }
        Ok(Moved::Whole)
    }

    /// Copies `item` to another provider, as `name`, where `landing` says:
    /// a file of the `version` a move read, where it names one.
    fn between_providers(job: &Job, fat: bool, source: &Arc<Api>, item: &FileInfo, name: &str, landing: Landing<'_>, version: Option<&Version>) -> Result<()> {
        crate::progress::check()?;
        let dest = &job.destination;
        if item.is_dir {
            let Landing::In(parent) = landing else { bail!("a folder gets no new version") };
            // A listing shows a link to a folder as the folder; walking it would
            // copy what it points at, or loop for ever on a link to a parent.
            require_real_folder(source, &item.path)?;
            whole_listing(source, item)?;
            let made = dest.create_directory(parent, name).with_context(|| format!("cannot create folder {name}"))?;
            let inside = made_path(dest, parent, name, made);
            let children = source.list(&item.path).with_context(|| format!("cannot list {}", item.path))?;
            // A local tree was measured before the transfer; a server's is measured as it is walked.
            if !source.is_local() {
                crate::progress::add_total(children.iter().filter(|child| !child.is_dir).map(|child| child.size).sum());
            }
            for child in children {
                let child_name = if fat { fat_safe(&child.name) } else { child.name.clone() };
                Self::between_providers(job, fat, source, &child, &child_name, Landing::In(&inside), None)?;
            }
            return Ok(());
        }
        // Imports take the file's own name, so it is staged under the name it gets.
        // Each file moves twice, through the staging folder, and one leg counts:
        // the download when it lands here, else the upload.
        let temp = temp_dir()?;
        let stage = temp.0.clone();
        let staged = stage.join(name);
        match source.local_path(&item.path)? {
            Some(path) => {
                fs::copy(&path, &staged).with_context(|| format!("cannot stage {}", item.name))?;
            }
            None => {
                // Under the name it gets, which is safe and has its type's extension.
                let named = FileInfo { name: name.to_string(), ..item.clone() };
                let download = || source.download_version(&named, version, &stage);
                let downloaded = match dest.is_local() {
                    true => download(),
                    false => crate::progress::uncounted(download),
                }
                .with_context(|| format!("cannot download {}", item.name))?;
                if !downloaded.starts_with(&stage) || !downloaded.is_file() {
                    bail!("the server sent {} somewhere unexpected", item.name);
                }
                if downloaded != staged {
                    fs::rename(&downloaded, &staged)?;
                }
            }
        }
        // Dropping `temp` removes the staged copy.
        let import = || match landing {
            Landing::In(parent) => dest.import_file(&staged, parent),
            Landing::Over(existing) => dest.replace_file(&staged, &existing.path),
        };
        match dest.is_local() {
            true => crate::progress::uncounted(import),
            false => import(),
        }
        .map(|_| ())
        .with_context(|| format!("cannot copy {}", item.name))
    }

    /// `name (copy N)`, free in `parent`.
    fn free_name(&self, parent: &str, name: &str) -> Result<String> {
        let taken: HashSet<String> = self.dest().list(parent)?.into_iter().map(|item| item.name).collect();
        Ok(keep_both_name(name, &taken))
    }
}

/// Fails for a local folder holding a name that is not UTF-8. Listings leave
/// such entries out, so the folder would never be wholly copied or emptied by a move.
fn whole_listing(api: &Api, folder: &FileInfo) -> Result<()> {
    match unlisted_name(api, &folder.path) {
        Some(unlisted) => bail!("{} holds {unlisted:?}, a name that is not UTF-8, which BoxBox cannot copy", folder.name),
        None => Ok(()),
    }
}

fn unlisted_name(api: &Api, path: &str) -> Option<std::ffi::OsString> {
    let real = api.local_path(path).ok().flatten()?;
    fs::read_dir(real).ok()?.flatten().map(|entry| entry.file_name()).find(|name| name.to_str().is_none())
}

/// Whether `item` lies inside `folder`, by its path or through links on the
/// way. Folders match by identity, since Windows finds `Foo` when asked for
/// `foo`. A final link at `folder` is the entry Replace deletes, not its target.
fn contains(api: &Api, folder: &str, item: &str) -> bool {
    if item.starts_with(&format!("{folder}/")) {
        return true;
    }
    let Some(folder) = api.entry_path(folder).ok().flatten().and_then(|path| entry_identity(&path)) else { return false };
    let Some(item) = api.entry_path(item).ok().flatten() else { return false };
    item.ancestors().skip(1).any(|ancestor| entry_identity(ancestor) == Some(folder))
}

fn require_real_folder(api: &Api, path: &str) -> Result<()> {
    // Server listings describe the link itself, so directory links are not walkable entries.
    if let Some(entry) = api.entry_path(path)? {
        let metadata = fs::symlink_metadata(&entry).with_context(|| format!("cannot inspect {path}"))?;
        anyhow::ensure!(metadata.is_dir(), "cannot walk {path}: the entry is a link or no longer a folder");
    }
    Ok(())
}

fn is_link(api: &Api, path: &str) -> bool {
    api.entry_path(path).ok().flatten().and_then(|entry| fs::symlink_metadata(entry).ok()).is_some_and(|metadata| metadata.file_type().is_symlink())
}

/// Whether `path` is `folder` or lies inside it as the disk sees them: through
/// links, a drive mounted inside, or Windows' case-blind names.
fn within(api: &Api, folder: &str, path: &str) -> bool {
    let real = |path: &str| fs::canonicalize(api.local_path(path).ok().flatten()?).ok();
    let (Some(folder), Some(path)) = (real(folder), real(path)) else { return false };
    let Some(folder) = entry_identity(&folder) else { return false };
    path.ancestors().any(|ancestor| entry_identity(ancestor) == Some(folder))
}

/// Two virtual paths on one local provider that name the same file, such as
/// `home/a.txt` and the same file through the System drive. A final link is
/// its own entry, not the file it points to.
fn same_local_file(api: &Api, left: &str, right: &str) -> bool {
    let identity = |path: &str| entry_identity(&api.entry_path(path).ok().flatten()?);
    identity(left).is_some_and(|left| identity(right) == Some(left))
}

/// Whether `path` on `source` and `other` on `destination` are one object,
/// which two saved buckets can reach by two paths.
fn same_object(source: &Api, path: &str, destination: &Api, other: &str) -> bool {
    source.object_location(path).is_some_and(|here| destination.object_location(other) == Some(here))
}

/// Whether the object or folder `path` on `source` is the folder `folder`
/// on `destination` or lies inside it, by where they really are.
fn object_within(source: &Api, path: &str, destination: &Api, folder: &str) -> bool {
    match (source.object_location(path), destination.object_location(folder)) {
        (Some(item), Some(folder)) => item.within(&folder),
        _ => false,
    }
}

/// The device and file number of an entry, not following a final link.
#[cfg(target_os = "linux")]
fn entry_identity(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    fs::symlink_metadata(path).ok().map(|metadata| (metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn entry_identity(path: &std::path::Path) -> Option<(u64, u64)> {
    crate::windows::file_id(path).map(|(volume, index)| (u64::from(volume), index))
}

pub fn same_provider(left: &Api, right: &Api) -> bool {
    left.identity() == right.identity()
}

/// Where an item lands on the destination.
#[derive(Clone, Copy)]
enum Landing<'a> {
    /// A new item in this folder.
    In(&'a str),
    /// A new version of the file already there.
    Over(&'a FileInfo),
}

/// Where a folder made in `parent` as `name` is: by its name on a
/// filesystem, server or bucket, by the ID Google Drive gave it.
fn made_path(dest: &Api, parent: &str, name: &str, made: FileInfo) -> String {
    match dest.capabilities().duplicate_names {
        false => join(parent, name),
        true => made.path,
    }
}

fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() { name.to_string() } else { format!("{parent}/{name}") }
}

/// `stem (copy N).ext`, counting from 1; the extension is the last dot not at either end.
pub fn keep_both_name(name: &str, taken: &HashSet<String>) -> String {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && dot < name.len() - 1 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    (1..).map(|number| format!("{stem} (copy {number}){extension}")).find(|candidate| !taken.contains(candidate)).unwrap_or_default()
}

/// A name FAT and exFAT accept: no `"*/:<>?\|` or control characters, and no
/// trailing dots or spaces, each replaced with `_`.
pub fn fat_safe(name: &str) -> String {
    let mut safe: String = name.chars().map(|letter| if letter.is_control() || "\"*/:<>?\\|".contains(letter) { '_' } else { letter }).collect();
    let kept = safe.trim_end_matches(['.', ' ']).len();
    if kept < safe.len() {
        let removed = safe.len() - kept;
        safe.truncate(kept);
        safe.extend(std::iter::repeat_n('_', removed));
    }
    safe
}

#[cfg(target_os = "linux")]
fn is_fat(folder: &Path) -> bool {
    const MSDOS: i64 = 0x4d44;
    const EXFAT: i64 = 0x2011_bab0;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()) else { return false };
    // SAFETY: `path` is NUL-terminated and `stats` outlives the call.
    unsafe {
        let mut stats: libc::statfs = std::mem::zeroed();
        libc::statfs(path.as_ptr(), &mut stats) == 0 && matches!(stats.f_type as i64, MSDOS | EXFAT)
    }
}

#[cfg(target_os = "linux")]
fn free_space(folder: &Path) -> Option<u64> {
    let path = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: as in `is_fat`.
    unsafe {
        let mut stats: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(path.as_ptr(), &mut stats) == 0).then(|| stats.f_bavail as u64 * stats.f_frsize as u64)
    }
}

#[cfg(target_os = "linux")]
fn same_device(path: &Path, folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    matches!((fs::symlink_metadata(path), fs::metadata(folder)), (Ok(left), Ok(right)) if left.dev() == right.dev())
}

#[cfg(windows)]
use crate::windows::{free_space, is_fat, same_device};

fn tree_size(path: &Path) -> u64 {
    let mut bytes = 0;
    let mut pending = vec![path.to_path_buf()];
    while let Some(path) = pending.pop() {
        let Ok(metadata) = fs::symlink_metadata(&path) else { continue };
        if metadata.is_dir() {
            pending.extend(fs::read_dir(&path).into_iter().flatten().flatten().map(|entry| entry.path()));
        } else {
            bytes += metadata.len();
        }
    }
    bytes
}

/// A move as a copy, then the original's removal. The original goes only
/// while it is still the item that was copied: one that changed, or another
/// item renamed to its path meanwhile, was never copied and stays.
fn move_by_copy(source: &Api, item: &FileInfo, copy: impl FnOnce() -> Result<()>, remove: impl FnOnce() -> Result<()>) -> Result<()> {
    let before = source.fingerprint(item)?;
    copy()?;
    crate::progress::check()?;
    if !source.unchanged(item, &before)? {
        return Err(ChangedMeanwhile(item.name.clone()).into());
    }
    remove()
}

fn crosses_devices(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| cause.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::CrossesDevices))
}

/// A staging folder, removed when dropped.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn next_stage() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A new folder only this user can open, in the system's temporary folder.
pub(crate) fn temp_dir() -> Result<TempDir> {
    temp_dir_in(&std::env::temp_dir(), "boxbox-transfer")
}

/// A new folder only this user can open, in `parent`, named `<prefix>-<pid>-<n>`.
pub(crate) fn temp_dir_in(parent: &Path, prefix: &str) -> Result<TempDir> {
    for _ in 0..100 {
        let path = parent.join(format!("{prefix}-{}-{}", std::process::id(), next_stage()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        match builder.create(&path) {
            Ok(()) => return Ok(TempDir(path)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    bail!("could not make a staging folder")
}

#[cfg(test)]
pub(crate) mod server_moves_test;
#[cfg(test)]
pub(crate) mod drive_copy_test;
#[cfg(test)]
mod drive_upload_test;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fixture(PathBuf);

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(files: &[&str]) -> (Fixture, Arc<Api>) {
        let root = std::env::temp_dir().join(format!("boxbox-transfer-test-{}-{}", std::process::id(), next_stage()));
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            if file.ends_with('/') {
                fs::create_dir_all(&path).unwrap();
            } else {
                fs::write(&path, file).unwrap();
            }
        }
        fs::create_dir_all(&root).unwrap();
        let api = Arc::new(Api::local_with_root(root.clone()).unwrap());
        (Fixture(root), api)
    }

    fn job(api: &Arc<Api>, mode: Mode, items: &[&str], parent: &str) -> Job {
        Job { mode, items: items.iter().map(|path| (api.clone(), api.stat(&format!("home/{path}")).unwrap())).collect(), destination: api.clone(), parent: format!("home/{parent}") }
    }

    /// Answers from a script and records the questions.
    fn scripted(answers: Vec<(Answer, bool)>) -> (RefCell<Vec<Question>>, RefCell<std::vec::IntoIter<(Answer, bool)>>) {
        (RefCell::new(Vec::new()), RefCell::new(answers.into_iter()))
    }

    /// A server whose `media` folder holds `a.txt`; sends each request line it gets.
    fn server_with_a_txt() -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (requests, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                while reader.read_line(&mut String::new()).is_ok_and(|read| read > 2) {}
                let body = r#"{"path":"media","items":[{"name":"a.txt","size":7,"isDir":false}]}"#;
                let _ = requests.send(line.trim().to_string());
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        (url, received)
    }

    #[test]
    fn a_name_taken_on_a_server_asks_first() {
        let (_root, local) = fixture(&["a.txt"]);
        let (url, requests) = server_with_a_txt();
        let server = Arc::new(Api::new(&url, None));
        let item = local.stat("home/a.txt").unwrap();
        let job = Job { mode: Mode::Copy, items: vec![(local.clone(), item)], destination: server, parent: "media".into() };
        let (asked, answers) = scripted(vec![(Answer::Skip, false)]);
        let ask = |question: Question, _| {
            asked.borrow_mut().push(question);
            answers.borrow_mut().next().unwrap()
        };
        let outcome = run(&job, &ask).unwrap();
        assert!(matches!(&asked.borrow()[..], [Question::Conflict { name, existing, .. }] if name == "a.txt" && existing.size == Some(7)));
        assert_eq!(outcome, Outcome { done: 0, skipped: 1, kept: Vec::new() });
        let sent: Vec<String> = requests.try_iter().collect();
        assert!(sent.iter().all(|line| line.starts_with("GET ")), "skipped, so nothing was sent: {sent:?}");
    }

    #[test]
    fn conflicts_skip_rename_replace_and_apply_to_all() {
        let (root, api) = fixture(&["src/a.txt", "src/b.txt", "src/c.txt", "dst/a.txt", "dst/b.txt", "dst/c.txt"]);
        let (asked, answers) = scripted(vec![(Answer::Rename, false), (Answer::Replace, true)]);
        let ask = |question: Question, _| {
            asked.borrow_mut().push(question);
            answers.borrow_mut().next().unwrap()
        };
        let outcome = run(&job(&api, Mode::Copy, &["src/a.txt", "src/b.txt", "src/c.txt"], "dst"), &ask).unwrap();
        // The second answer applied to the third item without asking.
        assert_eq!(asked.borrow().len(), 2);
        assert_eq!(outcome, Outcome { done: 3, skipped: 0, kept: Vec::new() });
        assert_eq!(fs::read_to_string(root.0.join("dst/a (copy 1).txt")).unwrap(), "src/a.txt");
        assert_eq!(fs::read_to_string(root.0.join("dst/a.txt")).unwrap(), "dst/a.txt");
        assert_eq!(fs::read_to_string(root.0.join("dst/c.txt")).unwrap(), "src/c.txt");
    }

    #[test]
    fn replacing_the_folder_that_holds_the_item_deletes_nothing() {
        let (root, api) = fixture(&["A/A/a.txt", "A/b.txt"]);
        let (asked, answers) = scripted(vec![(Answer::Replace, false), (Answer::Skip, false)]);
        let ask = |question: Question, _| {
            asked.borrow_mut().push(question);
            answers.borrow_mut().next().unwrap()
        };
        let job = Job { mode: Mode::Move, items: vec![(api.clone(), api.stat("home/A/A").unwrap())], destination: api.clone(), parent: "home".into() };
        let outcome = run(&job, &ask).unwrap();
        assert!(matches!(&asked.borrow()[1], Question::Failed { .. }), "the refusal is reported");
        assert_eq!(outcome.done, 0);
        assert!(root.0.join("A/A/a.txt").exists() && root.0.join("A/b.txt").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn replacing_a_link_to_the_items_folder_replaces_only_the_link() {
        let (root, api) = fixture(&["src/A/a.txt", "dst/"]);
        std::os::unix::fs::symlink("../src", root.0.join("dst/A")).unwrap();
        let (asked, answers) = scripted(vec![(Answer::Replace, false)]);
        let ask = |question: Question, _| {
            asked.borrow_mut().push(question);
            answers.borrow_mut().next().unwrap()
        };
        let outcome = run(&job(&api, Mode::Copy, &["src/A"], "dst"), &ask).unwrap();
        assert_eq!(outcome.done, 1);
        assert!(!fs::symlink_metadata(root.0.join("dst/A")).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(root.0.join("dst/A/a.txt")).unwrap(), "src/A/a.txt");
        assert!(root.0.join("src/A/a.txt").exists());
    }

    #[test]
    fn merging_folders_asks_again_inside_and_a_move_empties_the_source() {
        let (root, api) = fixture(&["src/docs/new.txt", "src/docs/same.txt", "dst/docs/same.txt", "dst/docs/old.txt"]);
        let (asked, answers) = scripted(vec![(Answer::Merge, false), (Answer::Skip, false)]);
        let ask = |question: Question, _| {
            asked.borrow_mut().push(question);
            answers.borrow_mut().next().unwrap()
        };
        let outcome = run(&job(&api, Mode::Move, &["src/docs"], "dst"), &ask).unwrap();
        assert!(matches!(&asked.borrow()[1], Question::Conflict { name, .. } if name == "same.txt"));
        assert_eq!(outcome.skipped, 1);
        assert_eq!(fs::read_to_string(root.0.join("dst/docs/new.txt")).unwrap(), "src/docs/new.txt");
        assert_eq!(fs::read_to_string(root.0.join("dst/docs/same.txt")).unwrap(), "dst/docs/same.txt");
        assert!(root.0.join("dst/docs/old.txt").exists());
        // The skipped file keeps its folder.
        assert!(root.0.join("src/docs/same.txt").exists());
        assert!(!root.0.join("src/docs/new.txt").exists());
    }

    #[test]
    fn a_move_merge_removes_the_empty_source_folders() {
        let (root, api) = fixture(&["src/docs/sub/a.txt", "dst/docs/sub/"]);
        let ask = |question, _| {
            assert!(matches!(question, Question::Conflict { .. }));
            (Answer::Merge, false)
        };
        assert_eq!(run(&job(&api, Mode::Move, &["src/docs"], "dst"), &ask).unwrap().skipped, 0);
        assert!(root.0.join("dst/docs/sub/a.txt").is_file());
        assert!(!root.0.join("src/docs").exists());
    }

    /// Home with `files`, and a Desktop on another filesystem, as a USB drive
    /// mounted there is; `None` where the temporary folders share one.
    #[cfg(target_os = "linux")]
    fn across_filesystems(files: &[&str]) -> Option<(Fixture, Fixture, Arc<Api>)> {
        let other = Fixture(Path::new("/dev/shm").join(format!("boxbox-transfer-test-{}-{}", std::process::id(), next_stage())));
        fs::create_dir_all(&other.0).ok()?;
        let (root, _) = fixture(files);
        if same_device(&root.0, &other.0) {
            return None;
        }
        std::os::unix::fs::symlink(&other.0, root.0.join("Desktop")).unwrap();
        let api = Arc::new(Api::local_with_root(root.0.clone()).unwrap());
        Some((root, other, api))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_move_across_filesystems_deletes_only_the_file_it_copied() {
        let Some((root, other, api)) = across_filesystems(&["a.txt", "b.txt"]) else {
            eprintln!("/dev/shm shares the temporary folder's filesystem; nothing to cross");
            return;
        };
        let renamed = api.rename("home/a.txt", "desktop/a.txt").unwrap_err();
        assert!(crosses_devices(&renamed), "the move copies: {renamed:#}");
        let item = api.stat("home/a.txt").unwrap();
        // While it is copied, a.txt is renamed away and b.txt takes its name.
        let copy = || {
            api.copy("home/a.txt", "desktop/a.txt")?;
            fs::rename(root.0.join("a.txt"), root.0.join("old.txt"))?;
            fs::rename(root.0.join("b.txt"), root.0.join("a.txt"))?;
            Ok(())
        };
        let error = move_by_copy(&api, &item, copy, || api.delete("home/a.txt", true)).unwrap_err();
        assert_eq!(error.to_string(), "“a.txt” changed while BoxBox was moving it, so the original was kept. The copy may be out of date.");
        let read = |path: PathBuf| fs::read_to_string(path).unwrap();
        assert_eq!((read(root.0.join("a.txt")), read(root.0.join("old.txt")), read(other.0.join("a.txt"))), ("b.txt".into(), "a.txt".into(), "a.txt".into()), "the file that took its name stays");

        // Unchanged, the move removes what it copied.
        let ask = |question, _| panic!("unexpected question: {question:?}");
        let job = Job { mode: Mode::Move, items: vec![(api.clone(), api.stat("home/old.txt").unwrap())], destination: api.clone(), parent: "desktop".into() };
        assert_eq!(run(&job, &ask).unwrap().done, 1);
        assert!(!root.0.join("old.txt").exists() && other.0.join("old.txt").is_file());
    }

    #[test]
    fn a_fat_move_removes_empty_sources_after_walking_the_tree() {
        let (root, api) = fixture(&["src/docs/sub/notes.txt", "dst/"]);
        let job = job(&api, Mode::Move, &["src/docs"], "dst");
        let ask = |question, _| panic!("unexpected question: {question:?}");
        let mut run = Run { job: &job, ask: &ask, policy: Policy::default(), outcome: Outcome::default(), fat: true, walking: Vec::new() };
        let (source, item) = &job.items[0];
        run.put(source, item, None, &job.parent, false).unwrap();
        assert!(root.0.join("dst/docs/sub/notes.txt").is_file());
        assert!(!root.0.join("src/docs").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_walked_folder_keeps_its_permissions_and_its_files() {
        use std::os::unix::fs::PermissionsExt as _;
        // A move across filesystems walks the folder, as does any copy that walks it.
        for (mode, folder) in [(Mode::Move, 0o700), (Mode::Copy, 0o700), (Mode::Move, 0o750)] {
            let (root, api) = fixture(&["src/private/secret.txt", "dst/"]);
            let set = |path: &str, bits| fs::set_permissions(root.0.join(path), fs::Permissions::from_mode(bits)).unwrap();
            set("src/private/secret.txt", 0o600);
            set("src/private", folder);
            let job = job(&api, mode, &["src/private"], "dst");
            let ask = |question, _| panic!("unexpected question: {question:?}");
            let mut run = Run { job: &job, ask: &ask, policy: Policy::default(), outcome: Outcome::default(), fat: false, walking: Vec::new() };
            let (source, item) = &job.items[0];
            run.walk_into(source, item, &job.parent, &item.name).unwrap();
            let bits = |path: &str| fs::symlink_metadata(root.0.join(path)).unwrap().permissions().mode() & 0o777;
            assert_eq!((bits("dst/private"), bits("dst/private/secret.txt")), (folder, 0o600), "{mode:?} of a {folder:o} folder");
            assert_eq!(root.0.join("src/private").exists(), mode == Mode::Copy);
        }
    }

    #[test]
    fn a_move_that_skips_a_large_folder_keeps_it_without_a_note() {
        let (root, api) = fixture(&["src/many/", "dst/many/"]);
        for index in 0..3000 {
            for side in ["src", "dst"] {
                fs::write(root.0.join(format!("{side}/many/{index}.txt")), "x").unwrap();
            }
        }
        let ask = |question, _| match question {
            Question::Conflict { existing, .. } if existing.is_dir => (Answer::Merge, false),
            Question::Conflict { .. } => (Answer::Skip, true),
            other => panic!("unexpected question: {other:?}"),
        };
        let outcome = run(&job(&api, Mode::Move, &["src/many"], "dst"), &ask).unwrap();
        assert_eq!((outcome.skipped, outcome.kept.len()), (3000, 0), "what was skipped is no news");
        assert_eq!(fs::read_dir(root.0.join("src/many")).unwrap().count(), 3000, "and it stays where it was");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_move_merge_never_walks_a_folder_link() {
        for source_is_link in [true, false] {
            let (root, api) = fixture(&["real/keep.txt", "src/", "dst/"]);
            let (link, folder) = if source_is_link { ("src/docs", "dst/docs") } else { ("dst/docs", "src/docs") };
            fs::create_dir(root.0.join(folder)).unwrap();
            fs::write(root.0.join(folder).join("untouched"), "data").unwrap();
            std::os::unix::fs::symlink("../real", root.0.join(link)).unwrap();
            let ask = |question, _| match question {
                Question::Conflict { .. } => (Answer::Merge, false),
                Question::Failed { error, .. } if error.contains("link") => (Answer::Skip, false),
                other => panic!("unexpected question: {other:?}"),
            };
            let outcome = run(&job(&api, Mode::Move, &["src/docs"], "dst"), &ask).unwrap();
            assert_eq!(outcome, Outcome { done: 0, skipped: 1, kept: Vec::new() });
            assert!(root.0.join("real/keep.txt").is_file());
            assert!(!root.0.join("real/untouched").exists());
            assert!(root.0.join(folder).join("untouched").is_file());
            assert!(fs::symlink_metadata(root.0.join(link)).unwrap().is_symlink());
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_failure_can_be_retried_or_skipped() {
        use std::os::unix::fs::PermissionsExt as _;
        let (root, api) = fixture(&["src/a.txt", "src/b.txt", "dst/"]);
        let set_mode = |mode| fs::set_permissions(root.0.join("dst"), fs::Permissions::from_mode(mode)).unwrap();
        set_mode(0o500);
        let asked = std::cell::Cell::new(0);
        // Skip the first; for the second, fix the folder and retry.
        let ask = |question: Question, _| {
            assert!(matches!(question, Question::Failed { .. }));
            asked.set(asked.get() + 1);
            match asked.get() {
                1 => (Answer::Skip, false),
                _ => {
                    set_mode(0o700);
                    (Answer::Retry, false)
                }
            }
        };
        let outcome = run(&job(&api, Mode::Copy, &["src/a.txt", "src/b.txt"], "dst"), &ask).unwrap();
        assert_eq!(outcome, Outcome { done: 1, skipped: 1, kept: Vec::new() });
        assert!(!root.0.join("dst/a.txt").exists());
        assert!(root.0.join("dst/b.txt").exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_folder_is_not_merged_into_itself_by_another_path() {
        let (root, api) = fixture(&["a/sub/a/old.txt", "a/new.txt"]);
        std::os::unix::fs::symlink(root.0.join("a"), root.0.join("alias")).unwrap();
        let asked = RefCell::new(Vec::new());
        let ask = |question: Question, _| {
            let answer = if matches!(question, Question::Conflict { .. }) { Answer::Merge } else { Answer::Skip };
            asked.borrow_mut().push(question);
            (answer, false)
        };
        let outcome = run(&job(&api, Mode::Copy, &["a"], "alias/sub"), &ask).unwrap();
        assert!(matches!(&asked.borrow()[..], [Question::Failed { error, .. }] if error.contains("inside itself")), "{:?}", asked.borrow());
        assert_eq!(outcome.done, 0);
        assert!(!root.0.join("a/sub/a/new.txt").exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn replacing_inside_the_source_by_another_path_deletes_nothing() {
        let (root, api) = fixture(&["a/sub/a/old.txt"]);
        std::os::unix::fs::symlink(root.0.join("a"), root.0.join("alias")).unwrap();
        for mode in [Mode::Copy, Mode::Move] {
            let asked = RefCell::new(Vec::new());
            let ask = |question: Question, _| {
                let answer = if matches!(question, Question::Conflict { .. }) { Answer::Replace } else { Answer::Skip };
                asked.borrow_mut().push(question);
                (answer, false)
            };
            run(&job(&api, mode, &["a"], "alias/sub"), &ask).unwrap();
            assert!(matches!(&asked.borrow()[..], [Question::Failed { error, .. }] if error.contains("inside itself")), "{:?}", asked.borrow());
            assert!(root.0.join("a/sub/a/old.txt").is_file());
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_link_to_a_folder_pastes_into_that_folder() {
        let (root, api) = fixture(&["docs/a.txt"]);
        std::os::unix::fs::symlink(root.0.join("docs"), root.0.join("shortcut")).unwrap();
        let ask = |question: Question, _| panic!("nothing to ask: {question:?}");
        let outcome = run(&job(&api, Mode::Copy, &["shortcut"], "docs"), &ask).unwrap();
        assert_eq!(outcome.done, 1);
        assert!(fs::symlink_metadata(root.0.join("docs/shortcut")).unwrap().file_type().is_symlink());
    }

    #[test]
    fn copying_into_its_own_folder_names_the_copy() {
        let (root, api) = fixture(&["dst/a.txt"]);
        let ask = |_: Question, _| panic!("nothing to ask");
        run(&job(&api, Mode::Copy, &["dst/a.txt"], "dst"), &ask).unwrap();
        assert!(root.0.join("dst/a (copy 1).txt").exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_same_file_by_another_path_is_named_not_replaced() {
        let (root, api) = fixture(&["dst/a.txt"]);
        std::os::unix::fs::symlink(root.0.join("dst"), root.0.join("alias")).unwrap();
        let ask = |_: Question, _| panic!("Replace must not be offered for the file itself");
        run(&job(&api, Mode::Copy, &["dst/a.txt"], "alias"), &ask).unwrap();
        assert_eq!(fs::read_to_string(root.0.join("dst/a.txt")).unwrap(), "dst/a.txt");
        assert!(root.0.join("dst/a (copy 1).txt").exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn moving_a_file_onto_itself_by_another_path_leaves_it() {
        let (root, api) = fixture(&["dst/a.txt"]);
        std::os::unix::fs::symlink(root.0.join("dst"), root.0.join("alias")).unwrap();
        let ask = |_: Question, _| panic!("nothing to ask");
        assert_eq!(run(&job(&api, Mode::Move, &["dst/a.txt"], "alias"), &ask).unwrap(), Outcome::default());
        assert!(root.0.join("dst/a.txt").exists());
        assert!(!root.0.join("dst/a (copy 1).txt").exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn moving_a_link_onto_its_target_asks() {
        let (root, api) = fixture(&["dst/a.txt", "src/"]);
        std::os::unix::fs::symlink(root.0.join("dst/a.txt"), root.0.join("src/a.txt")).unwrap();
        let asked = std::cell::Cell::new(false);
        let ask = |question: Question, _| {
            assert!(matches!(question, Question::Conflict { .. }));
            asked.set(true);
            (Answer::Skip, false)
        };
        run(&job(&api, Mode::Move, &["src/a.txt"], "dst"), &ask).unwrap();
        assert!(asked.get(), "a link and its target are two entries");
        assert!(fs::symlink_metadata(root.0.join("src/a.txt")).unwrap().file_type().is_symlink());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_link_to_a_folder_is_not_walked_onto_a_server() {
        let (root, local) = fixture(&["src/inner.txt"]);
        std::os::unix::fs::symlink("..", root.0.join("src/loop")).unwrap();
        let (url, requests) = server_with_a_txt();
        let item = local.stat("home/src/loop").unwrap();
        assert!(item.is_dir);
        let job = Job { mode: Mode::Copy, items: vec![(local.clone(), item)], destination: Arc::new(Api::new(&url, None)), parent: "media".into() };
        let asked = RefCell::new(Vec::new());
        let ask = |question: Question, _| {
            asked.borrow_mut().push(question);
            (Answer::Skip, false)
        };
        assert_eq!(run(&job, &ask).unwrap(), Outcome { done: 0, skipped: 1, kept: Vec::new() });
        assert!(matches!(&asked.borrow()[..], [Question::Failed { error, .. }] if error.contains("link")));
        let sent: Vec<String> = requests.try_iter().collect();
        assert!(sent.iter().all(|line| line.starts_with("GET ")), "nothing was created: {sent:?}");
    }

    #[test]
    fn a_cancelled_move_keeps_its_original() {
        let (root, local) = fixture(&["a.txt"]);
        let (url, _requests) = server_with_a_txt();
        let item = local.stat("home/a.txt").unwrap();
        let job = Job { mode: Mode::Move, items: vec![(local.clone(), item)], destination: Arc::new(Api::new(&url, None)), parent: "media/new".into() };
        let progress = crate::progress::Progress::default();
        progress.cancel();
        let ask = |_: Question, _| (Answer::Cancel, false);
        assert!(progress.scope(|| run(&job, &ask)).is_err());
        assert!(root.0.join("a.txt").exists());
    }

    #[test]
    fn fat_names() {
        assert_eq!(fat_safe("a:b?.txt"), "a_b_.txt");
        assert_eq!(fat_safe("notes. "), "notes__");
        assert_eq!(fat_safe("plain.md"), "plain.md");
        let taken: HashSet<String> = ["a (copy 1).txt".to_string()].into();
        assert_eq!(keep_both_name("a.txt", &taken), "a (copy 2).txt");
    }
}
