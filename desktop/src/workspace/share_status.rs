//! Reads a server's share links for the Shared and Expiry columns. Each folder
//! load asks again, so a link made or ended elsewhere shows up on the next one.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gpui::Context;

use super::Workspace;
use crate::api::Api;
use crate::components::{Column, Table};

/// Numbers reads in the order they start, so the newest one wins.
static READS: AtomicU64 = AtomicU64::new(0);

/// The providers being read, each with whether another read was asked for
/// while it ran. Panes on one server share its read.
#[derive(Default)]
pub(crate) struct ShareReads(Vec<(Arc<Api>, bool)>);

impl ShareReads {
    /// Whether a read of `api` may start now; otherwise one more is queued.
    fn start(&mut self, api: &Arc<Api>) -> bool {
        match self.0.iter_mut().find(|(running, _)| Arc::ptr_eq(running, api)) {
            Some((_, again)) => {
                *again = true;
                false
            }
            None => {
                self.0.push((api.clone(), false));
                true
            }
        }
    }

    /// Ends `api`'s read and says whether another was asked for meanwhile.
    fn finish(&mut self, api: &Arc<Api>) -> bool {
        let Some(index) = self.0.iter().position(|(running, _)| Arc::ptr_eq(running, api)) else { return false };
        self.0.swap_remove(index).1
    }
}

impl Workspace {
    /// Whether the folder lists show a share column.
    pub(crate) fn shows_share_columns(&self) -> bool {
        let columns = self.preferences.columns(Table::Files).columns(Table::Files);
        columns.contains(&Column::Shared) || columns.contains(&Column::Expiry)
    }

    /// Reads `api`'s links off the UI thread and gives them to every pane on it.
    /// This computer has no share links, so a local provider is left alone.
    pub(crate) fn load_share_status(&mut self, api: Arc<Api>, cx: &mut Context<Self>) {
        if api.is_local() || !self.shows_share_columns() || !self.share_reads.start(&api) {
            return;
        }
        let read_id = READS.fetch_add(1, Ordering::Relaxed) + 1;
        cx.spawn(async move |this, cx| {
            let request = api.clone();
            let statuses = cx
                .background_executor()
                .spawn(async move {
                    // Claiming links that may be gone is worse than showing none.
                    let statuses = match request.list_shares() {
                        Ok(shares) => crate::share_status::statuses(&shares, chrono::Utc::now().timestamp_millis()),
                        Err(error) => {
                            log::debug!("cannot read share links: {error:#}");
                            Default::default()
                        }
                    };
                    Arc::new(statuses)
                })
                .await;
            this.update(cx, |this, cx| {
                for id in this.all_pane_ids() {
                    if let Some(pane) = this.pane_mut_by_id(id).filter(|pane| Arc::ptr_eq(&pane.api, &api)) {
                        pane.set_shares(api.clone(), read_id, statuses.clone());
                    }
                }
                cx.notify();
                if this.share_reads.finish(&api) {
                    this.load_share_status(api, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Reads the links of every server a pane shows, once each.
    pub(crate) fn load_all_share_status(&mut self, cx: &mut Context<Self>) {
        let mut apis: Vec<Arc<Api>> = Vec::new();
        for id in self.all_pane_ids() {
            let Some(pane) = self.pane_by_id(id) else { continue };
            if !apis.iter().any(|api| Arc::ptr_eq(api, &pane.api)) {
                apis.push(pane.api.clone());
            }
        }
        for api in apis {
            self.load_share_status(api, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_has_one_read_and_queues_one_more() {
        let (one, two) = (Arc::new(Api::new("http://127.0.0.1:1", None)), Arc::new(Api::new("http://127.0.0.1:2", None)));
        let mut reads = ShareReads::default();
        assert!(reads.start(&one));
        assert!(reads.start(&two), "another server reads at the same time");
        assert!(!reads.start(&one) && !reads.start(&one));
        assert!(reads.finish(&one), "the asks during the read queue one more");
        assert!(!reads.finish(&two));
        assert!(reads.start(&one));
    }
}
