//! Renaming two or more items at once, as Thunar's bulk renamer does: F2,
//! the item menu's Rename and the command palette open it for the
//! selection. The pattern field holds text and tokens, the buttons below it
//! insert tokens, and the preview names every problem before anything
//! changes. What the dialog reads of the files (their folders' names, what
//! their contents are, when photos were taken) is read off the UI thread.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext, Context, Entity, Subscription, Window};

use super::operations::PaneTarget;
use super::Workspace;
use crate::api::{Api, FileInfo, ProviderId};
use crate::components::{InputEvent, Segment, TextField};
use crate::rename::pattern::{Case, DateFormat, DateSource, DateToken, Numbering, Piece, Replace, Rules, Source, Token};
use crate::rename::preview::{self, Content, Item, Names, Preview, Problem, Siblings};
use crate::rename::Batch;

/// How long the pattern rests before a server checks the names.
const CHECK_AFTER: Duration = Duration::from_millis(400);

/// The dialog's fields.
pub(crate) struct Fields {
    pub pattern: Entity<TextField>,
    pub find: Entity<TextField>,
    pub with: Entity<TextField>,
    pub start: Entity<TextField>,
    pub step: Entity<TextField>,
    pub digits: Entity<TextField>,
}

/// What the dialog's menus offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    Date,
    Case,
}

/// The dialog's run, from open to close.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Editing,
    Renaming,
    /// Nothing changed, and why; a server's refusal also marks the rows.
    Failed(String),
}

pub(crate) struct BulkRename {
    pub target: PaneTarget,
    pub api: Arc<Api>,
    pub batch: Batch,
    names: Names,
    items: Vec<Item>,
    /// The pattern field's text and atoms, as last read.
    segments: Vec<Segment>,
    /// The token each atom of the pattern field stands for.
    tokens: HashMap<u32, Token>,
    next_token: u32,
    pub numbering: Numbering,
    pub date_format: DateFormat,
    pub case: Case,
    replace: Replace,
    pub regex: bool,
    /// Whether the find and replace fields show.
    pub replacing: bool,
    pub menu: Option<Menu>,
    siblings: Siblings,
    /// What the provider said of each item and the name it said it of.
    checked: HashMap<String, (String, Problem)>,
    /// Bumped per change, so a late check of older names is dropped.
    revision: u64,
    dates_asked: bool,
    pub preview: Preview,
    pub stage: Stage,
    pub fields: Fields,
    _subscriptions: Vec<Subscription>,
}

impl BulkRename {
    pub fn rules(&self) -> Rules {
        let pieces = self
            .segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Text(text) => Some(Piece::Text(text.clone())),
                Segment::Atom { id, .. } => self.tokens.get(id).map(|token| Piece::Token(*token)),
            })
            .collect();
        Rules {
            pieces,
            replace: self.replace.clone(),
            case: self.case,
        }
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn has_number(&self) -> bool {
        self.tokens.values().any(|token| matches!(token, Token::Number(_)))
    }

    /// Recomputes the preview from the fields as they are.
    fn refresh(&mut self) {
        self.revision += 1;
        let rules = self.rules();
        let validate = validator(&self.api);
        let draft = preview::preview(&self.items, &rules, &self.siblings, self.names, &HashMap::new(), &validate);
        // A check counts only for the name it was made of.
        let checked: HashMap<String, Problem> = draft
            .rows
            .iter()
            .filter_map(|row| {
                self.checked
                    .get(&row.path)
                    .filter(|(name, _)| *name == row.new)
                    .map(|(_, problem)| (row.path.clone(), problem.clone()))
            })
            .collect();
        self.preview = if checked.is_empty() {
            draft
        } else {
            preview::preview(&self.items, &rules, &self.siblings, self.names, &checked, &validate)
        };
    }
}

/// Why the system would refuse `name`: this computer checks its own rules;
/// a server and a bucket check the basic ones and answer for the rest.
fn validator(api: &Api) -> impl Fn(&str) -> Option<String> {
    let local = api.is_local();
    move |name: &str| {
        let basic = crate::workspace::names::name_problem(name, std::iter::empty());
        if basic.is_some() || !local {
            return basic.or_else(|| (name.len() > 255).then(|| "A name can be at most 255 bytes.".to_string()));
        }
        crate::local::validate_name(name)
            .err()
            .map(|_| "The system cannot use this name.".to_string())
    }
}

/// A token's chip: what it writes for the first item.
fn label(token: &Token, first: Option<&Item>, numbering: Numbering) -> String {
    let sample = |source: DateSource, format: DateFormat| {
        let date = first.and_then(|item| match source {
            DateSource::Taken => item.source.taken,
            DateSource::Modified => None,
        });
        let date = date.or_else(|| first.and_then(|item| item.source.modified).and_then(crate::catalog::local_clock));
        date.map_or_else(
            || source.label().to_string(),
            |date| format!("{} {}", source.label(), format.write(date)),
        )
    };
    // Thin spaces pad the chip's text inside its rounded background.
    let text = match token {
        Token::Number(_) => format!("Number {}", numbering.at(0)),
        Token::Date(date) => sample(date.source, date.format),
        Token::OldName => "Old name".to_string(),
        Token::Extension => ".ext".to_string(),
    };
    format!("\u{2009}{text}\u{2009}")
}

impl Workspace {
    /// Opens the dialog for `items` of the pane `target`, in its order.
    pub(crate) fn open_bulk_rename(&mut self, target: PaneTarget, items: Vec<FileInfo>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_by_id(target.0) else { return };
        let api = pane.api.clone();
        let batch = Batch::of(&api.capabilities());
        let names = if cfg!(windows) && api.is_local() {
            Names::IgnoreCase
        } else {
            Names::Exact
        };
        let items: Vec<Item> = items
            .into_iter()
            .map(|file| Item {
                source: Source {
                    name: file.name.clone(),
                    is_dir: file.is_dir,
                    modified: file.mod_time,
                    taken: None,
                },
                path: file.path,
                content: None,
            })
            .collect();
        let field = |placeholder: &str, cx: &mut Context<Self>| cx.new(|cx| TextField::new(placeholder.to_string(), cx));
        let fields = Fields {
            pattern: field("Type a name", cx),
            find: field("Find", cx),
            with: field("Replace with", cx),
            start: field("1", cx),
            step: field("1", cx),
            digits: field("3", cx),
        };
        let numbering = Numbering::default();
        for (entity, value) in [
            (&fields.start, numbering.start.to_string()),
            (&fields.step, numbering.step.to_string()),
            (&fields.digits, numbering.digits.to_string()),
        ] {
            entity.update(cx, |field, cx| field.set_text(value.clone(), value.len()..value.len(), cx));
        }
        let subscriptions = [
            &fields.pattern,
            &fields.find,
            &fields.with,
            &fields.start,
            &fields.step,
            &fields.digits,
        ]
        .into_iter()
        .map(|entity| {
            cx.subscribe_in(entity, window, |this, _, event, window, cx| {
                this.on_bulk_rename_field(event, window, cx)
            })
        })
        .collect();
        let mut tokens = HashMap::new();
        tokens.insert(0, Token::OldName);
        tokens.insert(1, Token::Extension);
        let first = items.first();
        let segments = vec![
            Segment::Atom {
                id: 0,
                label: label(&Token::OldName, first, numbering),
            },
            Segment::Atom {
                id: 1,
                label: label(&Token::Extension, first, numbering),
            },
        ];
        fields.pattern.update(cx, |field, cx| field.set_segments(segments, cx));
        let mut state = BulkRename {
            target,
            api,
            batch,
            names,
            items,
            segments: Vec::new(),
            tokens,
            next_token: 2,
            numbering,
            date_format: DateFormat::default(),
            case: Case::Keep,
            replace: Replace::default(),
            regex: false,
            replacing: false,
            menu: None,
            siblings: Siblings::new(),
            checked: HashMap::new(),
            revision: 0,
            dates_asked: false,
            preview: Preview {
                rows: Vec::new(),
                broken: None,
            },
            stage: Stage::Editing,
            fields,
            _subscriptions: subscriptions,
        };
        state.segments = state.fields.pattern.read(cx).segments();
        state.refresh();
        let focus = gpui::Focusable::focus_handle(state.fields.pattern.read(cx), cx);
        self.bulk_rename = Some(state);
        self.context_menu = None;
        focus.focus(window, cx);
        self.read_rename_facts(cx);
        self.schedule_rename_check(cx);
        cx.notify();
    }

    /// Reads, off the UI thread, the names in each folder the batch touches
    /// and what each file's contents are.
    fn read_rename_facts(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.bulk_rename else { return };
        let api = state.api.clone();
        let paths: Vec<String> = state
            .items
            .iter()
            .filter(|item| !item.source.is_dir)
            .map(|item| item.path.clone())
            .collect();
        let mut folders: Vec<String> = state.items.iter().map(|item| item.folder().to_string()).collect();
        folders.sort();
        folders.dedup();
        // A server checks names itself, in its dry run.
        let list = !matches!(api.identity(), ProviderId::Server { .. });
        cx.spawn(async move |this, cx| {
            let (siblings, contents) = cx
                .background_executor()
                .spawn(async move {
                    let siblings: Siblings = match list {
                        true => folders
                            .into_iter()
                            .filter_map(|folder| {
                                Some((folder.clone(), api.list(&folder).ok()?.into_iter().map(|item| item.name).collect()))
                            })
                            .collect(),
                        false => Siblings::new(),
                    };
                    let contents = api.content_types(&paths).unwrap_or_default();
                    (siblings, contents)
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(state) = this.bulk_rename.as_mut() else { return };
                state.siblings = siblings;
                apply_contents(&mut state.items, contents);
                state.refresh();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads when each photo and video was taken, once a token needs it.
    fn read_capture_dates(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut().filter(|state| !state.dates_asked) else {
            return;
        };
        state.dates_asked = true;
        let api = state.api.clone();
        let paths: Vec<String> = state
            .items
            .iter()
            .filter(|item| !item.source.is_dir)
            .map(|item| item.path.clone())
            .collect();
        cx.spawn(async move |this, cx| {
            let dates = cx.background_executor().spawn(async move { api.capture_dates(&paths) }).await;
            this.update(cx, |this, cx| {
                let Some(state) = this.bulk_rename.as_mut() else { return };
                for item in &mut state.items {
                    item.source.taken = dates.get(&item.path).copied();
                }
                this.relabel_tokens(cx);
                if let Some(state) = this.bulk_rename.as_mut() {
                    state.refresh();
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks a server, once the pattern rests, which of the names it would refuse.
    fn schedule_rename_check(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.bulk_rename else { return };
        if !matches!(state.api.identity(), ProviderId::Server { .. }) {
            return;
        }
        let revision = state.revision;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHECK_AFTER).await;
            let ask = this.update(cx, |this, _| {
                let state = this
                    .bulk_rename
                    .as_ref()
                    .filter(|state| state.revision == revision && state.stage == Stage::Editing)?;
                Some((state.api.clone(), state.preview.moves()))
            });
            let Ok(Some((api, moves))) = ask else { return };
            let asked = moves.clone();
            let checked = cx.background_executor().spawn(async move { api.check_renames(&asked) }).await;
            this.update(cx, |this, cx| {
                let Some(state) = this.bulk_rename.as_mut().filter(|state| state.revision == revision) else {
                    return;
                };
                if let Ok(problems) = checked {
                    record(&mut state.checked, &moves, problems);
                    state.refresh();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn on_bulk_rename_field(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => self.bulk_rename_changed(cx),
            InputEvent::Submit => self.run_bulk_rename(window, cx),
            InputEvent::Cancel => self.close_bulk_rename(window, cx),
        }
    }

    /// Reads the fields again and redraws the preview.
    pub(crate) fn bulk_rename_changed(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut() else { return };
        let number = |field: &Entity<TextField>, cx: &Context<Self>| field.read(cx).text().trim().parse::<i64>().ok();
        let (start, step, digits) = (
            number(&state.fields.start, cx),
            number(&state.fields.step, cx),
            number(&state.fields.digits, cx),
        );
        state.numbering = Numbering {
            start: start.unwrap_or(state.numbering.start),
            step: step.unwrap_or(state.numbering.step),
            digits: digits.map_or(state.numbering.digits, |digits| digits.clamp(1, 12) as u8),
        };
        let numbering = state.numbering;
        for token in state.tokens.values_mut() {
            if let Token::Number(current) = token {
                *current = numbering;
            }
        }
        state.replace = Replace {
            find: state.fields.find.read(cx).text().to_string(),
            with: state.fields.with.read(cx).text().to_string(),
            regex: state.regex,
        };
        // A token deleted from the field is gone from the pattern.
        let segments = state.fields.pattern.read(cx).segments();
        state.tokens.retain(|id, _| {
            segments
                .iter()
                .any(|segment| matches!(segment, Segment::Atom { id: kept, .. } if kept == id))
        });
        state.segments = segments;
        if matches!(state.stage, Stage::Failed(_)) {
            state.stage = Stage::Editing;
        }
        let needs_dates = state.rules().needs_taken();
        state.refresh();
        self.relabel_tokens(cx);
        if needs_dates {
            self.read_capture_dates(cx);
        }
        self.schedule_rename_check(cx);
        cx.notify();
    }

    /// Writes each chip's sample again, as numbering or dates changed.
    fn relabel_tokens(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_ref() else { return };
        let labels: Vec<(u32, String)> = state
            .tokens
            .iter()
            .map(|(id, token)| (*id, label(token, state.items.first(), state.numbering)))
            .collect();
        let field = state.fields.pattern.clone();
        field.update(cx, |field, cx| {
            for (id, text) in labels {
                field.relabel_atom(id, &text, cx);
            }
        });
        if let Some(state) = self.bulk_rename.as_mut() {
            state.segments = field.read(cx).segments();
        }
    }

    /// Puts a token at the pattern's caret.
    pub(crate) fn insert_rename_token(&mut self, token: Token, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut() else { return };
        state.menu = None;
        let id = state.next_token;
        state.next_token += 1;
        let token = match token {
            Token::Number(_) => Token::Number(state.numbering),
            Token::Date(date) => Token::Date(DateToken {
                format: state.date_format,
                ..date
            }),
            other => other,
        };
        state.tokens.insert(id, token);
        let text = label(&token, state.items.first(), state.numbering);
        let field = state.fields.pattern.clone();
        field.update(cx, |field, cx| field.insert_atom(id, &text, cx));
        gpui::Focusable::focus_handle(field.read(cx), cx).focus(window, cx);
    }

    /// Writes every date token in `format`.
    pub(crate) fn set_rename_date_format(&mut self, format: DateFormat, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut() else { return };
        state.date_format = format;
        state.menu = None;
        for token in state.tokens.values_mut() {
            if let Token::Date(date) = token {
                date.format = format;
            }
        }
        self.relabel_tokens(cx);
        self.bulk_rename_changed(cx);
    }

    pub(crate) fn set_rename_case(&mut self, case: Case, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut() else { return };
        state.case = case;
        state.menu = None;
        self.bulk_rename_changed(cx);
    }

    pub(crate) fn toggle_rename_regex(&mut self, regex: bool, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut() else { return };
        state.regex = regex;
        self.bulk_rename_changed(cx);
    }

    /// Shows or hides find and replace; hidden, it replaces nothing.
    pub(crate) fn toggle_rename_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut() else { return };
        state.replacing = !state.replacing;
        let (replacing, find, with) = (state.replacing, state.fields.find.clone(), state.fields.with.clone());
        if !replacing {
            find.update(cx, |field, cx| field.set_text("", 0..0, cx));
            with.update(cx, |field, cx| field.set_text("", 0..0, cx));
        } else {
            gpui::Focusable::focus_handle(find.read(cx), cx).focus(window, cx);
        }
        self.bulk_rename_changed(cx);
    }

    pub(crate) fn toggle_rename_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut() else { return };
        state.menu = if state.menu == Some(menu) { None } else { Some(menu) };
        cx.notify();
    }

    pub(crate) fn close_bulk_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bulk_rename.as_ref().is_some_and(|state| state.stage == Stage::Renaming) {
            return;
        }
        self.bulk_rename = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Renames every item the preview lets through.
    pub(crate) fn run_bulk_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.bulk_rename.as_mut().filter(|state| state.stage != Stage::Renaming) else {
            return;
        };
        let moves = state.preview.moves();
        if moves.is_empty() {
            return;
        }
        state.stage = Stage::Renaming;
        let (api, target) = (state.api.clone(), state.target);
        let renaming = moves.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let api = api.clone();
                    async move { api.rename_many(&renaming) }
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.finish_bulk_rename(api, target, moves, result, cx);
                if this.bulk_rename.is_none() {
                    this.focus_handle.focus(window, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn finish_bulk_rename(
        &mut self,
        api: Arc<Api>,
        target: PaneTarget,
        moves: Vec<(String, String)>,
        result: anyhow::Result<()>,
        cx: &mut Context<Self>,
    ) {
        let done = match &result {
            Ok(()) => moves.clone(),
            Err(error) => error
                .downcast_ref::<crate::rename::Partial>()
                .map(|partial| partial.done.clone())
                .unwrap_or_default(),
        };
        if !done.is_empty() {
            let moved: Vec<(String, String)> = done.iter().map(|(path, name)| (path.clone(), sibling(path, name))).collect();
            if api.is_local() {
                self.follow_moves(&moved, cx);
            }
            self.last_undo = Some(super::undo::Undo::RenameMany {
                api: api.clone(),
                moves: moved
                    .iter()
                    .map(|(old, new)| (new.clone(), old.rsplit('/').next().unwrap_or_default().to_string()))
                    .collect(),
            });
            self.refresh_provider(api.clone(), cx);
            self.reselect(target, moved.into_iter().map(|(_, new)| new).collect());
        }
        match result {
            Ok(()) => {
                self.bulk_rename = None;
                let count = done.len();
                self.notify(
                    crate::components::ToastKind::Success,
                    format!("Renamed {count} {}", if count == 1 { "item" } else { "items" }),
                    cx,
                );
            }
            Err(error) => {
                if error
                    .downcast_ref::<crate::rename::Stopped>()
                    .is_some_and(|stopped| !stopped.remaining.is_empty())
                {
                    self.refresh_provider(api.clone(), cx);
                }
                let message = match error.downcast::<crate::rename::Refused>() {
                    Ok(refused) => {
                        if let Some(state) = self.bulk_rename.as_mut() {
                            let problems = refused.0;
                            record(&mut state.checked, &moves, problems);
                        }
                        "Nothing was renamed. The server refused the names marked below.".to_string()
                    }
                    Err(error) => format!("{error:#}"),
                };
                if let Some(state) = self.bulk_rename.as_mut() {
                    state.stage = Stage::Failed(message);
                    state.refresh();
                }
            }
        }
        cx.notify();
    }

    /// Selects `paths` in the pane once its folder lists them again.
    fn reselect(&mut self, target: PaneTarget, paths: Vec<String>) {
        if let Some(pane) = self.pane_mut_by_id(target.0) {
            pane.selected = paths.into_iter().collect();
        }
    }
}

/// `name` in the folder of `path`.
pub(super) fn sibling(path: &str, name: &str) -> String {
    match path.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{name}"),
        None => name.to_string(),
    }
}

fn record(checked: &mut HashMap<String, (String, Problem)>, moves: &[(String, String)], problems: HashMap<String, Problem>) {
    let names: HashMap<&String, &String> = moves.iter().map(|(path, name)| (path, name)).collect();
    for (path, _) in moves {
        checked.remove(path);
    }
    for (path, problem) in problems {
        if let Some(name) = names.get(&path) {
            checked.insert(path, ((*name).clone(), problem));
        }
    }
}

fn apply_contents(items: &mut [Item], mut contents: HashMap<String, Content>) {
    for item in items {
        item.content = contents.remove(&item.path);
    }
}
