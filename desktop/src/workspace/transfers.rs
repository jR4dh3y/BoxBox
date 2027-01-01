//! Paste, drop and download: a `transfer::run` on its own thread, which asks
//! this window when it meets a taken name, a failure or too little space, and
//! waits for the answer while the window stays responsive. A copy into a
//! Google Drive BoxBox may only view waits until the person allows adding
//! files, a question in the same queue as the transfers' own.

use std::path::PathBuf;
use std::sync::{mpsc, Arc};

use gpui::Context;

use super::drive_uploads::AddFiles;
use super::operations::{same_provider, ClipboardMode, FileClipboard, PaneTarget};
use super::Workspace;
use crate::api::{Api, FileInfo, Upload};
use crate::transfer::{self, Answer, Question};

/// Builds a transfer's job on its own thread, where finding the destination may wait.
type MakeJob = Box<dyn FnOnce() -> anyhow::Result<transfer::Job> + Send>;

/// A transfer about to start, as its job shows it.
struct Launch {
    title: String,
    /// The destination folder as the user sees it.
    folder: String,
    mode: transfer::Mode,
    /// Each provider whose panes are refreshed when it ends.
    affected: Vec<Arc<Api>>,
    /// Names the folders its questions mention.
    labels: Arc<Api>,
    job: MakeJob,
    /// The clipboard a paste came from, spent once its cut is moved.
    clipboard: Option<FileClipboard>,
    /// The pane a paste lands in. A download's folder is outside the window.
    pane: Option<PaneTarget>,
}

/// The job's title: the item as it arrives, so a Google Doc is `Report.docx`.
fn title(items: &[(Arc<Api>, FileInfo)]) -> String {
    match items {
        [(api, item)] => api.representation(item, crate::api::Purpose::Copy).name,
        items => format!("{} items", items.len()),
    }
}

/// Each provider once, by identity.
fn distinct<'a>(apis: impl Iterator<Item = &'a Arc<Api>>) -> Vec<Arc<Api>> {
    let mut distinct = Vec::<Arc<Api>>::new();
    for api in apis {
        if !distinct.iter().any(|known| same_provider(known, api)) {
            distinct.push(api.clone());
        }
    }
    distinct
}

/// A question from a running transfer, on screen until answered.
pub(crate) struct PendingQuestion {
    pub job: u64,
    pub question: Question,
    /// Whether "Apply to all" is offered: more of the same may follow.
    pub more: bool,
    pub apply_all: bool,
    /// The destination folder as the user sees it.
    pub folder: String,
    reply: mpsc::Sender<(Answer, bool)>,
}

/// What the window asks, oldest first. Only the first is shown, and its
/// buttons, its ✕ and Escape answer it; the rest wait behind it.
pub(crate) enum Asked {
    Transfer(PendingQuestion),
    /// A copy into Google Drive, held until adding files is allowed.
    AddFiles(AddFiles),
}

impl Workspace {
    /// The question on screen, when a transfer asked it.
    pub(crate) fn transfer_question(&self) -> Option<&PendingQuestion> {
        match self.questions.front() {
            Some(Asked::Transfer(pending)) => Some(pending),
            _ => None,
        }
    }

    /// Copies or moves `clipboard` into `parent`. Items already where they would
    /// go are left alone; a folder cannot go inside itself.
    pub(crate) fn run_paste(&mut self, target: PaneTarget, clipboard: FileClipboard, destination: Arc<Api>, parent: String, cx: &mut Context<Self>) {
        if self.operation_status.is_busy() {
            return;
        }
        if parent.is_empty() {
            self.set_operation_error("Choose a destination folder before pasting.", cx);
            return;
        }
        let into = destination.capabilities();
        match into.upload {
            Upload::No => {
                self.set_operation_error("Files cannot be copied here.", cx);
                return;
            }
            // Only a copy between two providers reaches Google Drive.
            _ if !into.writable && clipboard.entries.iter().any(|entry| same_provider(&entry.api, &destination)) => {
                self.set_operation_error("BoxBox cannot copy or move items within Google Drive yet.", cx);
                return;
            }
            Upload::AfterConsent => return self.ask_to_add_files(target, clipboard, destination, parent, cx),
            Upload::Yes => {}
        }
        let mode = match clipboard.mode {
            ClipboardMode::Copy => transfer::Mode::Copy,
            ClipboardMode::Cut => transfer::Mode::Move,
        };
        let mut items = Vec::new();
        for entry in &clipboard.entries {
            let same = same_provider(&entry.api, &destination);
            let path = &entry.item.path;
            if entry.item.is_dir && same && (parent == *path || parent.starts_with(&format!("{path}/"))) {
                self.set_operation_error("A folder cannot be copied or moved into itself.", cx);
                return;
            }
            if mode == transfer::Mode::Move && same && path.rsplit_once('/').map_or("", |(folder, _)| folder) == parent {
                continue;
            }
            items.push((entry.api.clone(), entry.item.clone()));
        }
        if items.is_empty() {
            self.set_operation_error("All selected items are already in this folder.", cx);
            return;
        }
        let launch = Launch {
            title: title(&items),
            folder: self.folder_label(&destination, &parent),
            mode,
            affected: distinct(items.iter().map(|(api, _)| api).chain(std::iter::once(&destination))),
            labels: destination.clone(),
            job: Box::new(move || Ok(transfer::Job { mode, items, destination, parent })),
            clipboard: Some(clipboard),
            pane: Some(target),
        };
        self.launch(launch, cx);
    }

    /// Copies `items` into `directory` on this computer, a folder chosen in
    /// the system's picker, as a download. Its job starts at once, so
    /// nothing the window does meanwhile can drop it; finding the folder
    /// among this computer's locations, which can wait on a network share,
    /// is the job's first step.
    pub(crate) fn download_into(&mut self, items: Vec<(Arc<Api>, FileInfo)>, directory: PathBuf, cx: &mut Context<Self>) {
        let home = self.home.api.clone();
        let folder = directory.file_name().map_or_else(|| directory.display().to_string(), |name| name.to_string_lossy().into_owned());
        let launch = Launch {
            title: title(&items),
            folder,
            mode: transfer::Mode::Copy,
            affected: distinct(items.iter().map(|(api, _)| api).chain(std::iter::once(&home))),
            labels: home.clone(),
            job: Box::new(move || {
                let (destination, parent) = match home.virtual_path(&directory) {
                    Some(parent) => (home, parent),
                    // A folder no location here reaches is one of its own.
                    None => (Arc::new(Api::local_with_root(directory).map_err(|error| error.context("Could not open the download folder"))?), "home".to_string()),
                };
                Ok(transfer::Job { mode: transfer::Mode::Copy, items, destination, parent })
            }),
            clipboard: None,
            pane: None,
        };
        self.launch(launch, cx);
    }

    /// Starts `launch` on its own thread, with its job, its questions and its
    /// end. A transfer runs beside the window's one operation and beside other
    /// transfers: it never sets `operation_status`, and its questions and its
    /// end touch only its own job.
    fn launch(&mut self, launch: Launch, cx: &mut Context<Self>) {
        let Launch { title, folder, mode, affected, labels, job: make_job, clipboard, pane } = launch;
        let (job, progress) = self.start_job(title, folder, mode == transfer::Mode::Move, cx);
        let (questions, asked) = async_channel::unbounded::<(Question, bool, mpsc::Sender<(Answer, bool)>)>();
        let (done, finished) = async_channel::bounded(1);
        let measured = progress.clone();
        let spawned = std::thread::Builder::new().name("transfer".into()).spawn(move || {
            let ask = |question: Question, more: bool| {
                let (reply, answer) = mpsc::channel();
                if questions.send_blocking((question, more, reply)).is_err() {
                    return (Answer::Cancel, false);
                }
                answer.recv().unwrap_or((Answer::Cancel, false))
            };
            let result = measured.scope(|| {
                let job_spec = make_job()?;
                transfer::measure(&job_spec);
                transfer::run(&job_spec, &ask)
            });
            let _ = done.send_blocking(result);
        });
        if let Err(error) = spawned {
            self.finish_transfer(job, Err(error.into()), cx);
            return;
        }
        // Questions arrive while the thread runs; the channel closes when it ends.
        let label_api = labels;
        cx.spawn(async move |this, cx| {
            while let Ok((question, more, reply)) = asked.recv().await {
                let shown = this.update(cx, |this, cx| {
                    let folder = match &question {
                        Question::Conflict { parent, .. } => this.folder_label(&label_api, parent),
                        _ => String::new(),
                    };
                    // Behind anything already asked; each answer goes to its own job.
                    this.questions.push_back(Asked::Transfer(PendingQuestion { job, question, more, apply_all: false, folder, reply }));
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = finished.recv().await.unwrap_or_else(|_| Err(anyhow::anyhow!("The transfer stopped")));
            this.update(cx, move |this, cx| {
                this.questions.retain(|asked| !matches!(asked, Asked::Transfer(pending) if pending.job == job));
                for api in affected {
                    this.refresh_provider(api, cx);
                }
                // A cut is spent once pasted; a drag leaves the clipboard alone.
                let spent = clipboard.is_some_and(|moved| this.file_clipboard.as_ref().is_some_and(|held| held.same_items(&moved)));
                if result.is_ok() && mode == transfer::Mode::Move && spent {
                    this.file_clipboard = None;
                }
                for folder in result.as_ref().map_or(&[][..], |outcome| &outcome.kept) {
                    this.notify(crate::components::ToastKind::Info, format!("Kept “{folder}” because it has items that were added during the move."), cx);
                }
                this.finish_transfer(job, result.map(|_| ()), cx);
                if pane.is_some_and(|pane| this.pane_by_id(pane.0).is_none()) {
                    this.notify(crate::components::ToastKind::Error, "The destination pane was closed during the transfer.", cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The dialog's answer goes back to the transfer that asked. Cancel also
    /// stops it, so its job shows as cancelled; other jobs go on.
    pub(crate) fn answer_transfer(&mut self, answer: Answer, cx: &mut Context<Self>) {
        if self.transfer_question().is_none() {
            return;
        }
        let Some(Asked::Transfer(pending)) = self.questions.pop_front() else { return };
        if answer == Answer::Cancel {
            if let Some(job) = self.jobs.iter().find(|job| job.id == pending.job) {
                job.progress.cancel();
            }
        }
        let _ = pending.reply.send((answer, pending.apply_all && pending.more));
        cx.notify();
    }
}

impl Workspace {
    /// A folder's name as the sidebar and path bar show it: a place's label
    /// (Documents, not `documents`), or the last part of the path.
    pub(crate) fn folder_label(&self, api: &Api, path: &str) -> String {
        // A Google Drive path ends in an ID.
        if let Some(label) = api.label(path) {
            return label;
        }
        if let Some((_, last)) = path.rsplit_once('/') {
            return last.to_string();
        }
        let roots = [&self.home.roots].into_iter().chain(self.tabs.iter().map(|pane| &pane.roots));
        roots
            .filter_map(|roots| match roots {
                crate::pane::Load::Loaded(roots) => roots.iter().find(|root| root.name == path),
                _ => None,
            })
            .next()
            .map_or_else(|| path.to_string(), |root| self.root_name(api, root).to_string())
    }
}
