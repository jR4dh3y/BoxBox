//! What the Shared and Expiry columns say about an item: its active share
//! links on a BoxBox server, joined to the listing by path.

use std::collections::HashMap;
use std::time::Duration;

use gpui::SharedString;

use crate::api::ShareSummary;

/// Upper bound for one expiry timer wait so far-future deadlines cannot
/// overflow monotonic timer arithmetic.
pub const MAX_EXPIRY_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

/// An item's active links. `expires_at` is the last of their deadlines in
/// milliseconds since the epoch, or `None` when one never ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareStatus {
    pub links: usize,
    pub expires_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PathShares {
    /// Active link deadlines (`None` = never expires), kept so status can be
    /// recomputed when any individual link expires.
    deadlines: Vec<Option<i64>>,
    status: ShareStatus,
}

fn summarize(deadlines: &[Option<i64>]) -> ShareStatus {
    debug_assert!(!deadlines.is_empty());
    let mut expires_at = deadlines[0];
    for &deadline in &deadlines[1..] {
        expires_at = expires_at.zip(deadline).map(|(known, deadline)| known.max(deadline));
    }
    ShareStatus { links: deadlines.len(), expires_at }
}

/// Active links grouped by path, retaining each link's deadline so counts and
/// expiry labels update as links expire without re-reading the server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShareStatuses {
    by_path: HashMap<String, PathShares>,
    next_expiry: Option<i64>,
}

impl ShareStatuses {
    pub fn get(&self, path: &str) -> Option<&ShareStatus> {
        self.by_path.get(path).map(|entry| &entry.status)
    }

    pub fn clear(&mut self) {
        self.by_path.clear();
        self.next_expiry = None;
    }

    /// The earliest active link deadline in milliseconds since the epoch, or
    /// `None` if no remaining links expire.
    pub fn next_expiry(&self) -> Option<i64> {
        self.next_expiry
    }

    /// How long to wait from `now` until the next expiry check, capped so
    /// far-future deadlines cannot overflow timer arithmetic.
    pub fn next_expiry_wait(&self, now: i64) -> Option<Duration> {
        let deadline = self.next_expiry?;
        let remaining_ms = deadline.saturating_sub(now).max(1) as u64;
        Some(Duration::from_millis(remaining_ms).min(MAX_EXPIRY_WAIT))
    }

    /// Drops links that ended by `now` and recomputes each affected path's
    /// status and the next upcoming deadline. Returns whether anything changed.
    pub fn expire(&mut self, now: i64) -> bool {
        if self.next_expiry.is_none_or(|deadline| deadline > now) {
            return false;
        }
        let mut next_expiry: Option<i64> = None;
        self.by_path.retain(|_, entry| {
            entry.deadlines.retain(|deadline| deadline.is_none_or(|deadline| deadline > now));
            if entry.deadlines.is_empty() {
                return false;
            }
            for &deadline in &entry.deadlines {
                if let Some(deadline) = deadline {
                    next_expiry = Some(next_expiry.map_or(deadline, |known| known.min(deadline)));
                }
            }
            entry.status = summarize(&entry.deadlines);
            true
        });
        self.next_expiry = next_expiry;
        true
    }
}

/// Each shared path's links, without those that ended by `now`.
pub fn statuses(shares: &[ShareSummary], now: i64) -> ShareStatuses {
    let mut by_path: HashMap<String, PathShares> = HashMap::new();
    let mut next_expiry: Option<i64> = None;
    for share in shares {
        let deadline = share.expires_at.as_deref().and_then(deadline_millis);
        if deadline.is_some_and(|deadline| deadline <= now) {
            continue;
        }
        if let Some(deadline) = deadline {
            next_expiry = Some(next_expiry.map_or(deadline, |known| known.min(deadline)));
        }
        by_path
            .entry(share.path.clone())
            .and_modify(|entry| {
                entry.deadlines.push(deadline);
                entry.status.links += 1;
                entry.status.expires_at = entry.status.expires_at.zip(deadline).map(|(known, deadline)| known.max(deadline));
            })
            .or_insert_with(|| PathShares { deadlines: vec![deadline], status: ShareStatus { links: 1, expires_at: deadline } });
    }
    ShareStatuses { by_path, next_expiry }
}

/// A deadline, or `None` for the zero time the server sends for "never".
fn deadline_millis(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text).ok().map(|date| date.timestamp_millis()).filter(|millis| *millis > 0)
}

pub fn shared_label(status: Option<&ShareStatus>) -> SharedString {
    match status {
        None => SharedString::default(),
        Some(status) if status.links == 1 => "Yes".into(),
        Some(status) => format!("{} links", status.links).into(),
    }
}

/// `date` formats a deadline the way the Modified column formats its dates.
pub fn expiry_label(status: Option<&ShareStatus>, date: impl FnOnce(i64) -> String) -> SharedString {
    match status {
        None => SharedString::default(),
        Some(ShareStatus { expires_at: None, .. }) => "Never".into(),
        Some(ShareStatus { expires_at: Some(millis), .. }) => date(*millis).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::SharePermissions;

    const NOW: i64 = 1_796_299_200_000; // 2026-12-03T12:00:00Z

    fn share(path: &str, expires_at: Option<&str>) -> ShareSummary {
        ShareSummary {
            id: format!("{path}:{expires_at:?}"),
            token: "t".into(),
            url: "/s/t".into(),
            file_name: path.into(),
            path: path.into(),
            permissions: SharePermissions::default(),
            max_upload_bytes: 0,
            is_folder: false,
            created_at: "2026-12-01T00:00:00Z".into(),
            expires_at: expires_at.map(str::to_string),
        }
    }

    #[test]
    fn one_link_reports_its_deadline() {
        let statuses = statuses(&[share("media/a.mp4", Some("2026-12-10T00:00:00Z"))], NOW);
        let status = statuses.get("media/a.mp4");
        assert_eq!(status, Some(&ShareStatus { links: 1, expires_at: Some(1_796_860_800_000) }));
        assert_eq!(shared_label(status).as_ref(), "Yes");
        assert_eq!(expiry_label(status, |millis| millis.to_string()).as_ref(), "1796860800000");
        assert!(statuses.get("media/b.mp4").is_none());
    }

    #[test]
    fn the_zero_time_means_never() {
        let statuses = statuses(&[share("a", Some("0001-01-01T00:00:00Z"))], NOW);
        assert_eq!(statuses.get("a"), Some(&ShareStatus { links: 1, expires_at: None }));
        assert_eq!(expiry_label(statuses.get("a"), |_| unreachable!()).as_ref(), "Never");
        assert_eq!(statuses.next_expiry(), None);
    }

    #[test]
    fn several_links_report_the_last_deadline_and_never_wins() {
        let later = statuses(&[share("a", Some("2026-12-10T00:00:00Z")), share("a", Some("2026-12-20T00:00:00Z"))], NOW);
        assert_eq!(later.get("a"), Some(&ShareStatus { links: 2, expires_at: Some(1_797_724_800_000) }));
        assert_eq!(shared_label(later.get("a")).as_ref(), "2 links");
        let never = statuses(&[share("a", Some("2026-12-10T00:00:00Z")), share("a", None)], NOW);
        assert_eq!(never.get("a"), Some(&ShareStatus { links: 2, expires_at: None }));
    }

    #[test]
    fn a_link_that_ended_does_not_count() {
        let statuses = statuses(&[share("a", Some("2026-12-01T00:00:00Z")), share("b", Some("2026-12-01T00:00:00Z")), share("b", None)], NOW);
        assert!(statuses.get("a").is_none());
        assert_eq!(statuses.get("b"), Some(&ShareStatus { links: 1, expires_at: None }));
        assert_eq!(shared_label(None).as_ref(), "");
    }

    #[test]
    fn expire_updates_counts_and_deadlines_as_individual_links_end() {
        let first = 1_796_860_800_000; // 2026-12-10T00:00:00Z
        let second = 1_797_724_800_000; // 2026-12-20T00:00:00Z
        let mut table = statuses(
            &[
                share("a", Some("2026-12-10T00:00:00Z")),
                share("a", Some("2026-12-20T00:00:00Z")),
                share("b", Some("2026-12-10T00:00:00Z")),
                share("b", None),
            ],
            NOW,
        );
        assert_eq!(table.next_expiry(), Some(first));
        assert!(!table.expire(first - 1), "nothing changes before the earliest deadline");
        assert!(table.expire(first), "the first deadline drops both expiring links");
        assert_eq!(table.get("a"), Some(&ShareStatus { links: 1, expires_at: Some(second) }));
        assert_eq!(table.get("b"), Some(&ShareStatus { links: 1, expires_at: None }));
        assert_eq!(table.next_expiry(), Some(second));
        assert!(table.expire(second), "the second deadline removes path a");
        assert!(table.get("a").is_none());
        assert_eq!(table.get("b"), Some(&ShareStatus { links: 1, expires_at: None }));
        assert_eq!(table.next_expiry(), None);
        assert_eq!(table.next_expiry_wait(second), None);
    }

    #[test]
    fn next_expiry_wait_clamps_far_future_and_elapsed_deadlines() {
        let table = statuses(&[share("far", Some("2099-01-01T00:00:00Z"))], NOW);
        assert_eq!(table.next_expiry_wait(NOW), Some(MAX_EXPIRY_WAIT));
        let soon = statuses(&[share("soon", Some("2026-12-10T00:00:00Z"))], NOW);
        assert_eq!(soon.next_expiry_wait(1_796_860_800_000), Some(Duration::from_millis(1)));
    }
}
