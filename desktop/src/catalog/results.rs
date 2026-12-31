//! Tabs are views of one completed search. Keep the provider's rank within each kind.
use super::{search::Found, Kind};
use crate::api::FileInfo;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    All,
    Photos,
    Videos,
    Documents,
    Audio,
}

impl Tab {
    pub const OPTIONS: [(Self, &'static str); 5] = [
        (Self::All, "All"),
        (Self::Photos, "Photos"),
        (Self::Videos, "Videos"),
        (Self::Documents, "Documents"),
        (Self::Audio, "Audio"),
    ];
    fn of(kind: Kind) -> Self {
        match kind {
            Kind::Image => Self::Photos,
            Kind::Video => Self::Videos,
            Kind::Audio => Self::Audio,
            Kind::Pdf | Kind::Text | Kind::Document => Self::Documents,
            _ => Self::All,
        }
    }
}

#[derive(Default)]
pub(crate) struct Results {
    pub tab: Tab,
    pub media: usize,
    pub groups: [Arc<Vec<FileInfo>>; 5],
}

impl Results {
    pub fn new(items: Vec<FileInfo>, found: &Found) -> Self {
        let mut results = Self::default();
        let mut media = Vec::new();
        let mut rest = Vec::new();
        for item in items {
            let tab = Tab::of(found.kind(&item));
            if tab != Tab::All {
                Arc::make_mut(&mut results.groups[tab as usize]).push(item.clone());
            }
            if matches!(tab, Tab::Photos | Tab::Videos) {
                media.push(item)
            } else {
                rest.push(item)
            }
        }
        results.media = media.len();
        media.extend(rest);
        results.groups[0] = Arc::new(media);
        results
    }
}
