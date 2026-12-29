//! Search only the active provider. Opening the palette never sends a query to other accounts.

use std::{collections::HashSet, sync::Arc, time::Duration};

use gpui::Context;

use super::{Api, FileInfo, Load, Palette, RemoteAccessEntry, Run, Scope, SearchState, Workspace};
use crate::api::{drive::search::Filters, ProviderId};
use crate::search;

pub(super) const LIMIT: usize = 40;

pub(super) fn covers(grant: &RemoteAccessEntry, path: &str) -> bool {
    grant.available && grant.capabilities.view && (grant.path == path
        || (grant.is_dir && path.strip_prefix(&grant.path).is_some_and(|rest| rest.starts_with('/'))))
}

impl Palette {
    pub(super) fn permitted(&self, path: &str, api: &Api) -> bool {
        !matches!(api.identity(), ProviderId::Server { .. })
            || matches!(&self.access, Load::Loaded(access) if access.iter().any(|grant| covers(grant, path)))
    }

    pub(crate) fn can_reveal(&self, path: &str, api: &Api) -> bool {
        path.rsplit_once('/').is_some_and(|(folder, _)| self.permitted(folder, api))
    }
}

struct Lookup {
    api: Arc<Api>,
    path: String,
    text: String,
    listed: Arc<Vec<FileInfo>>,
    access: Vec<RemoteAccessEntry>,
    hidden: bool,
    run: Arc<Run>,
}

#[derive(Default)]
struct Matches {
    items: Vec<FileInfo>,
    failed: bool,
}

impl Lookup {
    fn find(&self, partial: &mut dyn FnMut(Vec<FileInfo>)) -> anyhow::Result<Matches> {
        let query = search::Query::parse(&self.text);
        let request = |path| search::Request { path, query: &query, hidden: self.hidden, cancel: &self.run.cancel };
        let can = self.api.capabilities();
        let items = if !can.search || matches!(self.path.as_str(), "recent" | "network") && self.api.is_local() {
            search::rank_listed(self.listed.as_ref().clone(), &request(&self.path))
        } else if can.filters {
            let page = self.api.search_page(&self.path, &self.text, &Filters::default(), chrono::Local::now(), None, &self.run)?;
            page.items.into_iter().filter(|item| self.hidden || !item.is_hidden()).collect()
        } else if matches!(self.api.identity(), ProviderId::Server { .. }) {
            return Ok(self.search_server(&query, partial));
        } else {
            self.api.search(&request(&self.path), partial)?
        };
        Ok(Matches { items, failed: false })
    }

    /// A paired account can have disjoint grants or just one file, even when a drive is open.
    fn search_server(&self, query: &search::Query, partial: &mut dyn FnMut(Vec<FileInfo>)) -> Matches {
        let mut found = Matches::default();
        let mut searched = HashSet::new();
        for grant in &self.access {
            if self.run.stopped() { break; }
            if !covers(grant, &grant.path) || !searched.insert(&grant.path)
                || self.access.iter().any(|other| other.path != grant.path && covers(other, &grant.path)) {
                continue;
            }
            let request = search::Request { path: &grant.path, query, hidden: self.hidden, cancel: &self.run.cancel };
            let batch = if grant.is_dir {
                self.api.search(&request, partial)
            } else if query.rank(&grant.name).is_some() {
                self.api.shared_file(&grant.path).map(|file| vec![file])
            } else { continue };
            let Ok(items) = batch else { found.failed = true; continue };
            found.items.extend(items.into_iter().filter(|item| covers(grant, &item.path)));
            found.items = search::rank_listed(found.items, &search::Request { path: "", ..request });
            found.items.truncate(LIMIT);
            if !found.items.is_empty() { partial(found.items.clone()); }
        }
        found
    }
}

impl Workspace {
    pub(crate) fn refresh_palette_access(&mut self, cx: &mut Context<Self>) {
        let api = self.pane().api.clone();
        let Some(palette) = &mut self.command_palette else { return };
        if !matches!(api.identity(), ProviderId::Server { .. }) {
            palette.access = Load::Loaded(Vec::new());
            return self.search_palette(cx);
        }
        palette.access = Load::Loading;
        let field = palette.field.clone();
        self.search_palette(cx);
        cx.spawn(async move |this, cx| {
            let access = cx.background_executor().spawn(async move { api.my_access() }).await;
            this.update(cx, |this, cx| {
                let Some(palette) = this.command_palette.as_mut().filter(|p| p.field == field) else { return };
                palette.access = match access {
                    Ok(grants) => Load::Loaded(grants),
                    Err(_) => Load::Failed("Can’t verify server access.".into()),
                };
                this.search_palette(cx);
            }).ok();
        }).detach();
    }

    pub(super) fn search_palette(&mut self, cx: &mut Context<Self>) {
        let pane = self.pane();
        let api = pane.api.clone();
        let listed = pane.items.clone();
        let hidden = pane.show_hidden_files;
        let path = if pane.is_at_root() && api.is_local() { "home".to_string() } else { pane.path.clone() };
        let display = self.palette_path(&path);
        let Some(palette) = &mut self.command_palette else { return };
        palette.run.stop();
        let run = Arc::new(Run::default());
        palette.run = run.clone();
        palette.results.clear();
        palette.error = None;
        palette.moved = false;
        palette.search = SearchState::Idle;
        palette.cursor = 0;
        palette.scroll.set_offset(Default::default());
        let files = matches!(palette.scope, Scope::All | Scope::Files);
        let can = api.capabilities();
        palette.hint = if !can.search || (api.is_local() && matches!(path.as_str(), "recent" | "network")) {
            "Files in this listing only".into()
        } else if can.filters {
            "Files in Google Drive".into()
        } else if matches!(api.identity(), ProviderId::Server { .. }) {
            "Files on this server".into()
        } else {
            format!("Files in {display}")
        };
        let access = match &palette.access {
            Load::Loaded(access) => access,
            Load::Failed(message) => {
                palette.error = Some(message.clone());
                return self.rebuild_palette(cx);
            }
            Load::Loading => {
                palette.search = SearchState::Waiting;
                return self.rebuild_palette(cx);
            }
        };
        if !files || search::active_query(&palette.query).is_none() { return self.rebuild_palette(cx); }
        let lookup = Lookup { api, path, text: palette.query.clone(), listed, access: access.clone(), hidden, run: run.clone() };
        palette.search = SearchState::Waiting;
        self.rebuild_palette(cx);
        let journey = crate::profile::journey("palette: results", || lookup.text.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(180)).await;
            if run.stopped() { return; }
            let pending = run.clone();
            let workspace = this.clone();
            let spinner = cx.spawn(async move |cx| {
                cx.background_executor().timer(crate::pane::SPINNER_DELAY).await;
                if !pending.stopped() {
                    workspace.update(cx, |this, cx| {
                        if let Some(palette) = this.command_palette.as_mut().filter(|p| p.search == SearchState::Waiting) {
                            palette.search = SearchState::Searching;
                            cx.notify();
                        }
                    }).ok();
                }
            });
            let (send, receive) = async_channel::bounded(1);
            let work = cx.background_executor().spawn(async move {
                let result = lookup.find(&mut |mut items| {
                    items.truncate(LIMIT);
                    let _ = send.try_send(Ok(Matches { items, failed: false }));
                });
                let _ = send.send(result).await;
            });
            let mut journey = journey;
            while let Ok(result) = receive.recv().await {
                if run.stopped() { return; }
                this.update(cx, |this, cx| {
                    let Some(palette) = &mut this.command_palette else { return };
                    match result {
                        Ok(Matches { mut items, failed }) => {
                            items.truncate(LIMIT);
                            palette.results = items;
                            if failed { palette.error = Some("Some locations couldn’t be searched.".into()); }
                        }
                        Err(_) => {
                            palette.results.clear();
                            palette.error = Some("Couldn’t search this location.".into());
                        }
                    }
                    this.rebuild_palette(cx);
                    crate::profile::ready(journey.take());
                }).ok();
            }
            work.await;
            drop(spinner);
            if !run.stopped() {
                this.update(cx, |this, cx| {
                    if let Some(palette) = &mut this.command_palette {
                        palette.search = SearchState::Idle;
                        cx.notify();
                    }
                }).ok();
            }
        }).detach();
    }
}
