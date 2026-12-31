//! A server's indexing and processing settings, which only its owners see
//! (`/api/v1/catalog`, `/api/v1/processing`).

use serde::{Deserialize, Serialize};

/// What a folder may send to the processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Consent {
    Text,
    Photos,
    Scans,
    Audio,
    Video,
}

impl Consent {
    pub const ALL: [Self; 5] = [Self::Text, Self::Photos, Self::Scans, Self::Audio, Self::Video];

    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Photos => "Photos",
            Self::Scans => "Scans",
            Self::Audio => "Audio",
            Self::Video => "Video",
        }
    }

    /// What is sent, in the words of `docs/search-and-gallery.md`.
    pub fn sends(self) -> &'static str {
        match self {
            Self::Text => "Text BoxBox read from documents",
            Self::Photos => "Images, scaled to 768 pixels",
            Self::Scans => "Images that look like pages, to read their words",
            Self::Audio => "30-second stretches of sound",
            Self::Video => "Up to 24 frames, and the soundtrack",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FolderState {
    Indexing {
        #[serde(default)]
        seen: u64,
    },
    Ready,
    Paused,
    Unavailable {
        #[serde(default)]
        reason: String,
    },
    #[serde(other)]
    Unknown,
}

/// Why a folder is checked on a timer instead of watched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PollReason {
    Network,
    Limit,
    Unsupported,
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Watch {
    Live,
    Polling {
        #[serde(default)]
        reason: Option<PollReason>,
        #[serde(default, rename = "everyMinutes")]
        every_minutes: u32,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexedFolder {
    pub id: i64,
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub added_by: String,
    pub read_contents: bool,
    pub state: FolderState,
    pub watch: Watch,
    #[serde(default)]
    pub files: u64,
    /// Files whose contents are still to be read.
    #[serde(default)]
    pub pending: u64,
    #[serde(default)]
    pub consent: Vec<Consent>,
}

/// The word a folder's row shows, and how it is coloured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Live,
    Indexing(Option<u8>),
    Checked(u32),
    Paused,
    Unavailable(String),
}

impl IndexedFolder {
    pub fn status(&self) -> Status {
        match (&self.state, &self.watch) {
            (FolderState::Indexing { .. }, _) => {
                let percent = (self.files > 0).then(|| (100 * self.files.saturating_sub(self.pending) / self.files).min(99) as u8);
                Status::Indexing(percent)
            }
            (FolderState::Paused, _) => Status::Paused,
            (FolderState::Unavailable { reason }, _) => Status::Unavailable(reason.clone()),
            (_, Watch::Polling { every_minutes, .. }) => Status::Checked((*every_minutes).max(1)),
            _ => Status::Live,
        }
    }
}

impl Status {
    pub fn word(&self) -> String {
        match self {
            Self::Live => "Live".into(),
            Self::Indexing(Some(percent)) => format!("Indexing {percent}%"),
            Self::Indexing(None) => "Indexing".into(),
            Self::Checked(minutes) => format!("Checked every {minutes} min"),
            Self::Paused => "Paused".into(),
            Self::Unavailable(reason) if reason.is_empty() => "Unavailable".into(),
            Self::Unavailable(reason) => format!("Unavailable: {reason}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExclusionKind {
    Name,
    Path,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Exclusion {
    pub id: i64,
    pub kind: ExclusionKind,
    pub value: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    #[serde(default)]
    pub settings_bytes: u64,
    #[serde(default)]
    pub catalog_bytes: u64,
    #[serde(default)]
    pub thumbnail_bytes: u64,
}

/// `GET /api/v1/catalog`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSettings {
    pub paused: bool,
    #[serde(default)]
    pub poll_minutes: u32,
    pub folders: Vec<IndexedFolder>,
    #[serde(default)]
    pub exclusions: Vec<Exclusion>,
    #[serde(default)]
    pub storage: Storage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Off,
    Ollama,
    #[serde(rename = "openai")]
    OpenAi,
    Gemini,
}

impl Provider {
    pub const OPTIONS: [(Self, &'static str); 4] = [(Self::Off, "Off"), (Self::Ollama, "Ollama"), (Self::OpenAi, "OpenAI-compatible server"), (Self::Gemini, "Gemini API")];

    pub fn label(self) -> &'static str {
        Self::OPTIONS.iter().find(|(provider, _)| *provider == self).map_or("Off", |(_, label)| label)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DestinationKind {
    ThisServer,
    LocalNetwork,
    Internet,
    #[serde(other)]
    Unknown,
}

impl DestinationKind {
    /// Where the data goes, as Settings names it.
    pub fn place(self) -> &'static str {
        match self {
            Self::ThisServer => "This server",
            Self::LocalNetwork => "Your network",
            Self::Internet => "The internet",
            Self::Unknown => "Elsewhere",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Destination {
    pub kind: DestinationKind,
    #[serde(default)]
    pub host: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    #[serde(default)]
    pub requests: u64,
    #[serde(default)]
    pub tokens: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    #[serde(default)]
    pub month: String,
    #[serde(default)]
    pub requests: u64,
    #[serde(default)]
    pub tokens: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProcessingStateKind {
    Off,
    Idle,
    Working,
    Paused,
    Limit,
    Unreachable,
    KeyMissing,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ProcessingState {
    pub kind: ProcessingStateKind,
    #[serde(default)]
    pub waiting: u64,
    #[serde(default)]
    pub reason: String,
}

impl ProcessingState {
    /// The state as a word, and whether it is a problem.
    pub fn word(&self) -> (String, bool) {
        match self.kind {
            ProcessingStateKind::Off => ("Off".into(), false),
            ProcessingStateKind::Idle => ("Ready".into(), false),
            ProcessingStateKind::Working if self.waiting > 0 => (format!("Working, {} waiting", self.waiting), false),
            ProcessingStateKind::Working => ("Working".into(), false),
            ProcessingStateKind::Paused => ("Paused".into(), false),
            ProcessingStateKind::Limit => ("Monthly limit reached".into(), true),
            ProcessingStateKind::Unreachable => ("Not answering".into(), true),
            ProcessingStateKind::KeyMissing => ("No API key in the server's configuration".into(), true),
            ProcessingStateKind::Unknown => (self.reason.clone(), false),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Send {
    pub folder_id: i64,
    pub path: String,
    #[serde(default)]
    pub kinds: Vec<Consent>,
}

/// `GET /api/v1/processing`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Processing {
    pub provider: Provider,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub embed_model: String,
    #[serde(default)]
    pub read_model: String,
    #[serde(default)]
    pub key_set: bool,
    /// Set when config.yaml or the environment fixes the choice.
    #[serde(default)]
    pub managed_by: Option<String>,
    #[serde(default)]
    pub destination: Option<Destination>,
    pub paused: bool,
    #[serde(default)]
    pub limit: Limit,
    #[serde(default)]
    pub usage: Usage,
    pub state: ProcessingState,
    #[serde(default)]
    pub sends: Vec<Send>,
}

/// `PUT /api/v1/processing` and its test.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingChoice {
    pub provider: Provider,
    pub endpoint: String,
    pub embed_model: String,
    pub read_model: String,
    pub limit: Limit,
}

impl Processing {
    pub fn choice(&self) -> ProcessingChoice {
        ProcessingChoice { provider: self.provider, endpoint: self.endpoint.clone(), embed_model: self.embed_model.clone(), read_model: self.read_model.clone(), limit: self.limit }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_reads_as_the_doc_writes_it() {
        let body = r#"{"paused":false,"pollMinutes":10,"folders":[
            {"id":3,"path":"home/Pictures","name":"Pictures","addedBy":"mira","addedAt":"2026-12-28T10:00:00Z","readContents":true,
             "state":{"kind":"indexing","seen":4200},"watch":{"kind":"live"},"files":18204,"pending":310,"consent":["photos"]},
            {"id":4,"path":"media/archive","name":"archive","readContents":false,"state":{"kind":"ready"},"watch":{"kind":"polling","reason":"network","everyMinutes":10},"files":5,"pending":0,"consent":[]},
            {"id":5,"path":"media/gone","name":"gone","readContents":true,"state":{"kind":"unavailable","reason":"The folder is missing"},"watch":{"kind":"live"},"files":0,"pending":0,"consent":[]}],
            "exclusions":[{"id":1,"kind":"name","value":"node_modules"}],"storage":{"settingsBytes":98304,"catalogBytes":41943040,"thumbnailBytes":0}}"#;
        let settings: CatalogSettings = serde_json::from_str(body).unwrap();
        let words: Vec<String> = settings.folders.iter().map(|folder| folder.status().word()).collect();
        assert_eq!(words, ["Indexing 98%", "Checked every 10 min", "Unavailable: The folder is missing"]);
        assert_eq!(settings.folders[0].consent, [Consent::Photos]);
        assert_eq!(settings.exclusions[0].kind, ExclusionKind::Name);
        assert_eq!(settings.storage.catalog_bytes, 41_943_040);
    }

    #[test]
    fn processing_reads_where_data_goes() {
        let body = r#"{"provider":"ollama","endpoint":"http://192.168.1.20:11434","embedModel":"embeddinggemma-2","readModel":"gemma4:e2b","keySet":false,
            "destination":{"kind":"local-network","host":"192.168.1.20:11434"},"paused":false,"limit":{"requests":50000,"tokens":0},
            "usage":{"month":"2026-12","requests":12400,"tokens":3100000,"bytesSent":734003200},"state":{"kind":"working","waiting":1200},
            "sends":[{"folderId":3,"path":"home/Pictures","kinds":["photos","scans"]}],"inputs":{"image":true,"audio":true}}"#;
        let processing: Processing = serde_json::from_str(body).unwrap();
        assert_eq!(processing.provider, Provider::Ollama);
        assert_eq!(processing.destination.unwrap().kind.place(), "Your network");
        assert_eq!(processing.state.word().0, "Working, 1200 waiting");
        let choice = serde_json::to_value(Processing { managed_by: None, ..serde_json::from_str::<Processing>(body).unwrap() }.choice()).unwrap();
        assert_eq!(choice["provider"], "ollama");
        assert_eq!(choice["embedModel"], "embeddinggemma-2");
        let keyless: ProcessingState = serde_json::from_str(r#"{"kind":"key-missing"}"#).unwrap();
        assert!(keyless.word().1);
    }
}
