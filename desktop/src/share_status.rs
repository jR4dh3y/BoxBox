//! What the Shared and Expiry columns say about an item: its active share
//! links on a BoxBox server, joined to the listing by path.

use std::collections::HashMap;

use gpui::SharedString;

use crate::api::ShareSummary;

/// An item's active links. `expires_at` is the last of their deadlines in
/// milliseconds since the epoch, or `None` when one never ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareStatus {
    pub links: usize,
    pub expires_at: Option<i64>,
}

pub type ShareStatuses = HashMap<String, ShareStatus>;

/// Each shared path's links, without those that ended by `now`.
pub fn statuses(shares: &[ShareSummary], now: i64) -> ShareStatuses {
    let mut statuses = ShareStatuses::new();
    for share in shares {
        let deadline = share.expires_at.as_deref().and_then(deadline_millis);
        if deadline.is_some_and(|deadline| deadline <= now) {
            continue;
        }
        statuses
            .entry(share.path.clone())
            .and_modify(|status| {
                status.links += 1;
                status.expires_at = status.expires_at.zip(deadline).map(|(known, deadline)| known.max(deadline));
            })
            .or_insert(ShareStatus { links: 1, expires_at: deadline });
    }
    statuses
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
        assert!(!statuses.contains_key("media/b.mp4"));
    }

    #[test]
    fn the_zero_time_means_never() {
        let statuses = statuses(&[share("a", Some("0001-01-01T00:00:00Z"))], NOW);
        assert_eq!(statuses.get("a"), Some(&ShareStatus { links: 1, expires_at: None }));
        assert_eq!(expiry_label(statuses.get("a"), |_| unreachable!()).as_ref(), "Never");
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
        assert!(!statuses.contains_key("a"));
        assert_eq!(statuses.get("b"), Some(&ShareStatus { links: 1, expires_at: None }));
        assert_eq!(shared_label(None).as_ref(), "");
    }
}
