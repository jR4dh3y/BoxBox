use std::{
    fs,
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::api::{SharePermissions, ShareSummary};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WallpaperFit {
    Fit,
    #[default]
    Fill,
    Stretch,
    Center,
    Tile,
}

impl WallpaperFit {
    /// `WALLPAPER_DISPLAY_OPTIONS` in `utils/wallpaper.ts`.
    pub(crate) const OPTIONS: [(Self, &'static str); 5] = [
        (Self::Fill, "Crop to fill"),
        (Self::Fit, "Fit on screen"),
        (Self::Stretch, "Stretch"),
        (Self::Center, "Center"),
        (Self::Tile, "Tile"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AccentColor {
    #[default]
    Blue,
    Purple,
    Green,
    Orange,
    Rose,
}

impl AccentColor {
    pub(crate) const fn hex(self) -> u32 {
        match self {
            Self::Blue => 0x4a9eff,
            Self::Purple => 0xa78bfa,
            Self::Green => 0x2ecc71,
            Self::Orange => 0xf39c12,
            Self::Rose => 0xf472b6,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ServerConnection {
    #[serde(default = "new_connection_id")]
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) url: String,
}

/// An S3-compatible bucket added on this computer. Its secret access key is
/// in the keyring, under this id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BucketConnection {
    pub(crate) id: String,
    pub(crate) service: crate::s3::Service,
    pub(crate) bucket: String,
    /// The folder of the bucket shown as its top; empty for all of it.
    #[serde(default)]
    pub(crate) folder: String,
    pub(crate) access_key_id: String,
}

impl BucketConnection {
    /// "〈bucket〉 · S3", as the sidebar and the Overview name it.
    pub(crate) fn label(&self) -> String {
        format!("{} · S3", self.bucket)
    }

    /// The endpoint's host, as the Overview and Settings show it.
    pub(crate) fn host(&self) -> Option<String> {
        self.service.bucket(&self.bucket).ok().map(|bucket| bucket.host().to_string())
    }
}

/// A Google account signed in on this computer. Its refresh token and client
/// secret are in the keyring, under this id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DriveConnection {
    pub(crate) id: String,
    pub(crate) account_email: String,
    /// The OAuth client it signed in with: BoxBox's own, or one from Advanced.
    pub(crate) client_id: String,
}

/// Whether this profile has answered "Choose a starting point". A profile is
/// new only with no settings file and no saved server, Google account,
/// rclone location or bucket (`Startup::deferred`); a file from before the
/// card has no `starting_point`, and loads as answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartingPoint {
    /// The first launch: the window opens with the card.
    Unanswered,
    /// Any choice, Skip for now or Escape.
    #[default]
    Answered,
}

/// A Google Drive remote that rclone on this computer has, used as a
/// location. Only the remote's name is kept: rclone keeps its sign-in, and
/// is asked for the rest each time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RcloneLocation {
    pub(crate) id: String,
    pub(crate) remote: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DesktopSettings {
    pub(crate) wallpaper: Option<PathBuf>,
    pub(crate) wallpaper_fit: WallpaperFit,
    /// The window is see-through, so the compositor can blur what is behind it.
    pub(crate) transparent: bool,
    pub(crate) accent: AccentColor,
    pub(crate) custom_accent: Option<u32>,
    pub(crate) accent_from_wallpaper: bool,
    /// Paired servers, in the shape every BoxBox build reads.
    pub(crate) connections: Vec<ServerConnection>,
    /// Google accounts signed in on this computer. A field of their own, which
    /// builds without Google Drive skip, so they still read every server.
    pub(crate) google_drives: Vec<DriveConnection>,
    /// rclone's Google Drive remotes used as locations, in a field of their own too.
    pub(crate) rclone_drives: Vec<RcloneLocation>,
    /// S3-compatible buckets added on this computer, in a field older builds skip.
    pub(crate) buckets: Vec<BucketConnection>,
    pub(crate) starting_point: StartingPoint,
    #[serde(skip)]
    pub(crate) load_error: Option<String>,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            wallpaper: None,
            wallpaper_fit: WallpaperFit::default(),
            transparent: false,
            accent: AccentColor::default(),
            custom_accent: None,
            accent_from_wallpaper: true,
            connections: Vec::new(),
            google_drives: Vec::new(),
            rclone_drives: Vec::new(),
            buckets: Vec::new(),
            starting_point: StartingPoint::default(),
            load_error: None,
        }
    }
}

impl DesktopSettings {
    /// The saved settings. With no file this may be the first launch, which
    /// `Startup::deferred` settles with the preferences file.
    pub(crate) fn load() -> Self {
        let path = settings_path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Self { starting_point: StartingPoint::Unanswered, ..Self::default() }
            }
            Err(error) => {
                return Self {
                    load_error: Some(format!("Could not read desktop settings: {error}")),
                    ..Self::default()
                }
            }
        };

        let mut settings = match serde_json::from_slice::<Self>(&bytes) {
            Ok(settings) => settings,
            Err(error) => {
                return Self {
                    load_error: Some(format!("Could not read desktop settings: {error}")),
                    ..Self::default()
                }
            }
        };

        let original_len = settings.connections.len() + settings.google_drives.len() + settings.rclone_drives.len() + settings.buckets.len();
        settings.connections.retain_mut(|connection| {
            if connection.id.is_empty() {
                return false;
            }
            let Ok(name) = validate_connection_name(&connection.name) else {
                return false;
            };
            let Ok(url) = validate_server_url(&connection.url) else {
                return false;
            };
            connection.name = name.to_string();
            connection.url = url;
            true
        });
        settings.google_drives.retain(|drive| validate_drive_connection(drive).is_ok());
        settings.rclone_drives.retain(|location| validate_rclone_location(location).is_ok());
        settings.buckets.retain(|bucket| validate_bucket_connection(bucket).is_ok());
        if settings.connections.len() + settings.google_drives.len() + settings.rclone_drives.len() + settings.buckets.len() != original_len {
            settings.load_error = Some(
                "Some saved connections were invalid and have been omitted.".to_string(),
            );
        }
        settings
    }

    /// Validates and serialises the settings for `persist::DESKTOP_SETTINGS`.
    pub(crate) fn encode(&self) -> Result<Vec<u8>, String> {
        for connection in &self.connections {
            if connection.id.is_empty() {
                return Err("Could not save desktop settings: saved connection has no id.".into());
            }
            validate_connection_name(&connection.name)
                .map_err(|error| format!("Could not save desktop settings: {error}"))?;
            validate_server_url(&connection.url)
                .map_err(|error| format!("Could not save desktop settings: {error}"))?;
        }
        for drive in &self.google_drives {
            validate_drive_connection(drive).map_err(|error| format!("Could not save desktop settings: {error}"))?;
        }
        for location in &self.rclone_drives {
            validate_rclone_location(location).map_err(|error| format!("Could not save desktop settings: {error}"))?;
        }
        for bucket in &self.buckets {
            validate_bucket_connection(bucket).map_err(|error| format!("Could not save desktop settings: {error}"))?;
        }
        serde_json::to_vec_pretty(self).map_err(|error| format!("Could not encode desktop settings: {error}"))
    }
}

fn validate_drive_connection(drive: &DriveConnection) -> Result<(), String> {
    if drive.id.is_empty() {
        return Err("A Google Drive connection has no id.".into());
    }
    if !crate::google::valid_email(&drive.account_email) {
        return Err("A Google Drive connection has no valid account address.".into());
    }
    if drive.client_id.is_empty() || drive.client_id.len() > 256 || drive.client_id.chars().any(|letter| letter.is_control() || letter.is_whitespace()) {
        return Err("A Google Drive connection has no valid client ID.".into());
    }
    Ok(())
}

fn validate_rclone_location(location: &RcloneLocation) -> Result<(), String> {
    if location.id.is_empty() {
        return Err("An rclone location has no id.".into());
    }
    if !crate::rclone::detect::valid_name(&location.remote) {
        return Err("An rclone location has no valid remote name.".into());
    }
    Ok(())
}

/// A bucket as saved: where it is, which of its folders, and an access key
/// ID; the error is what the dialog shows.
pub(crate) fn validate_bucket_connection(bucket: &BucketConnection) -> Result<(), String> {
    if bucket.id.is_empty() {
        return Err("A bucket has no id.".into());
    }
    bucket.service.bucket(&bucket.bucket)?;
    if !valid_access_key_id(&bucket.access_key_id) {
        return Err("Enter the access key ID.".into());
    }
    validate_bucket_folder(&bucket.folder)
}

/// A key ID is one word of letters, digits and the like.
pub(crate) fn valid_access_key_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && !id.chars().any(|letter| letter.is_control() || letter.is_whitespace())
}

/// A folder of the bucket by its path, such as `photos/2024`: no empty, `.` or `..` step.
pub(crate) fn validate_bucket_folder(folder: &str) -> Result<(), String> {
    let folder = folder.trim_matches('/');
    if folder.is_empty() {
        return Ok(());
    }
    let valid = folder.len() <= 512 && folder.split('/').all(crate::api::bucket::valid_step) && !folder.chars().any(char::is_control);
    if valid { Ok(()) } else { Err("Enter the folder as a path in the bucket, such as photos/2024, or leave it empty.".into()) }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ShareExpiry {
    #[default]
    Never,
    OneDay,
    OneWeek,
    OneMonth,
}

impl ShareExpiry {

    pub(crate) const OPTIONS: [(Self, &'static str); 4] =
        [(Self::Never, "Never"), (Self::OneDay, "1 day"), (Self::OneWeek, "7 days"), (Self::OneMonth, "30 days")];

    pub(crate) const fn seconds(self) -> Option<i64> {
        match self {
            Self::Never => None,
            Self::OneDay => Some(86_400),
            Self::OneWeek => Some(604_800),
            Self::OneMonth => Some(2_592_000),
        }
    }
}

/// The open settings dialog. Its text lives in the workspace's settings fields:
/// name, URL and pairing code, or the first field for a share path or upload limit.
pub(crate) enum SettingsDialog {
    EditConnection { index: Option<usize> },
    /// The server has no credential for this computer, or refused it.
    Pair { connection: ServerConnection, reason: String },
    RemoveConnection { index: usize, name: String },
    CreateShare { permissions: SharePermissions, expires: ShareExpiry },
    EditShare { id: String, label: String, permissions: SharePermissions },
    RevokeShare { id: String, label: String },
    GoogleDrive(GoogleSignIn),
    DisconnectGoogleDrive { id: String, account: String },
    RemoveRcloneDrive { id: String, remote: String },
    /// Adding an S3-compatible bucket, or giving a saved one its secret again.
    Bucket(BucketDialog),
    RemoveBucket { id: String, label: String },
}

/// The bucket dialog. Its text lives in the bucket settings fields.
pub(crate) struct BucketDialog {
    pub(crate) service: crate::s3::service::Kind,
    /// The saved bucket being set up again, or `None` for a new one.
    pub(crate) editing: Option<String>,
    pub(crate) test: BucketTest,
}

/// Where the dialog's connection test is; a failure's reason is the panel's
/// error. A pass holds only for the values it tested.
pub(crate) enum BucketTest {
    Idle,
    /// With `saving`, a bucket that passes is kept.
    Running { attempt: u64, saving: bool },
    Passed,
    Failed,
}

impl BucketTest {
    /// Whether a Save is under way: it keeps the values it tested.
    pub(crate) fn saving(&self) -> bool {
        matches!(self, Self::Running { saving: true, .. })
    }
}

/// The Google Drive sign-in dialog.
pub(crate) enum GoogleSignIn {
    /// Before the browser opens; `advanced` unfolds the own-client fields.
    Choosing { advanced: bool },
    /// Google's consent page is open in the browser.
    Waiting(SignInCancel),
}

/// Stops a sign-in waiting on the browser once the dialog showing it goes,
/// however it goes.
pub(crate) struct SignInCancel(pub(crate) Arc<AtomicBool>);

impl Drop for SignInCancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub(crate) enum ShareListState {
    Idle,
    Loading {
        server: String,
        provider: Arc<crate::api::Api>,
    },
    Loaded {
        server: String,
        provider: Arc<crate::api::Api>,
        shares: Vec<ShareSummary>,
    },
    Failed {
        server: String,
        provider: Arc<crate::api::Api>,
        error: String,
    },
}

impl Default for ShareListState {
    fn default() -> Self {
        Self::Idle
    }
}

pub(crate) struct SettingsPanelState {
    pub(crate) dialog: Option<SettingsDialog>,
    pub(crate) shares: ShareListState,
    pub(crate) busy: bool,
    pub(crate) error: Option<String>,
    pub(crate) notice: Option<String>,
    pub(crate) share_request: u64,
    /// Other apps' Open and Save dialogs are BoxBox's; read when Settings opens.
    #[cfg(target_os = "linux")]
    pub(crate) picker: bool,
}

impl Default for SettingsPanelState {
    fn default() -> Self {
        Self {
            dialog: None,
            shares: ShareListState::Idle,
            busy: false,
            error: None,
            notice: None,
            share_request: 0,
            #[cfg(target_os = "linux")]
            picker: false,
        }
    }
}

pub(crate) fn validate_connection(name: &str, url: &str) -> Result<ServerConnection, String> {
    let name = validate_connection_name(name)?;
    let url = validate_server_url(url)?;
    Ok(ServerConnection {
        id: new_connection_id(),
        name: name.to_string(),
        url,
    })
}

fn validate_connection_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Connection name cannot be empty.".to_string());
    }
    if name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(
            "Connection name must be at most 80 characters without control characters."
                .to_string(),
        );
    }
    Ok(name)
}

pub(crate) fn validate_server_url(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Server URL cannot be empty.".to_string());
    }
    if input.chars().any(char::is_whitespace) || input.chars().any(char::is_control) {
        return Err("Server URL cannot contain whitespace or control characters.".to_string());
    }
    if input.contains('?') || input.contains('#') {
        return Err("Server URL cannot include a query string or fragment.".to_string());
    }

    let (scheme, rest) = input
        .split_once("://")
        .ok_or_else(|| "Server URL must start with http:// or https://.".to_string())?;
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" => "http",
        "https" => "https",
        _ => return Err("Server URL must use http:// or https://.".to_string()),
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let path = &rest[authority_end..];
    if authority.is_empty() || authority.contains('@') {
        return Err("Server URL must contain a host and cannot include user information.".to_string());
    }
    validate_authority(authority)?;
    Ok(format!("{scheme}://{authority}{path}"))
}

fn validate_authority(authority: &str) -> Result<(), String> {
    let port = if let Some(bracketed) = authority.strip_prefix('[') {
        let (address, suffix) = bracketed
            .split_once(']')
            .ok_or_else(|| "Server URL contains an invalid IPv6 host.".to_string())?;
        address
            .parse::<std::net::Ipv6Addr>()
            .map_err(|_| "Server URL contains an invalid IPv6 host.".to_string())?;
        if suffix.is_empty() {
            None
        } else {
            Some(
                suffix
                    .strip_prefix(':')
                    .ok_or_else(|| "Server URL contains an invalid port.".to_string())?,
            )
        }
    } else {
        let mut pieces = authority.split(':');
        let host = pieces.next().unwrap_or_default();
        let port = pieces.next();
        if pieces.next().is_some() {
            return Err("IPv6 server addresses must use brackets.".to_string());
        }
        if host.is_empty() || !valid_host(host) {
            return Err("Server URL contains an invalid host.".to_string());
        }
        port
    };

    if let Some(port) = port {
        let port = port
            .parse::<u16>()
            .map_err(|_| "Server URL contains an invalid port.".to_string())?;
        if port == 0 {
            return Err("Server URL port must be between 1 and 65535.".to_string());
        }
    }
    Ok(())
}

pub(crate) fn new_connection_id() -> String {
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{timestamp:x}-{:x}-{sequence:x}", std::process::id())
}

fn valid_host(host: &str) -> bool {
    if host.len() > 253 {
        return false;
    }
    let labels = host.strip_suffix('.').unwrap_or(host).split('.');
    let mut found_label = false;
    for label in labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return false;
        }
        found_label = true;
    }
    found_label
}

/// Keep wallpaper bytes in app storage so moving the selected source cannot break startup.
pub(crate) fn store_wallpaper(bytes: &[u8], digest: &str) -> Result<PathBuf, String> {
    let path = settings_path().with_file_name(format!("wallpaper-{digest}.image"));
    crate::persist::atomic_write(&path, bytes).map_err(|error| format!("Could not save wallpaper: {error}"))?;
    Ok(path)
}

fn settings_path() -> PathBuf {
    crate::persist::DESKTOP_SETTINGS.path().to_path_buf()
}


#[cfg(test)]
mod tests {
    use super::*;

    /// `SavedConnection` and `DesktopSettings` as builds before Google Drive have them.
    #[derive(Deserialize)]
    struct OldSavedConnection {
        #[serde(default = "new_connection_id")]
        id: String,
        name: String,
        url: String,
    }

    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct OldDesktopSettings {
        wallpaper: Option<PathBuf>,
        wallpaper_fit: WallpaperFit,
        transparent: bool,
        accent: AccentColor,
        custom_accent: Option<u32>,
        accent_from_wallpaper: bool,
        connections: Vec<OldSavedConnection>,
    }

    fn with_a_google_drive() -> DesktopSettings {
        DesktopSettings {
            wallpaper_fit: WallpaperFit::Tile,
            accent: AccentColor::Rose,
            connections: vec![ServerConnection { id: "a1".into(), name: "nas".into(), url: "http://nas:8080".into() }],
            google_drives: vec![DriveConnection { id: "g1".into(), account_email: "ann@example.com".into(), client_id: "123.apps.googleusercontent.com".into() }],
            ..DesktopSettings::default()
        }
    }

    #[test]
    fn an_older_build_reads_every_server_and_setting_beside_a_google_drive() {
        let written = with_a_google_drive().encode().unwrap();
        let OldDesktopSettings { wallpaper, wallpaper_fit, transparent, accent, custom_accent, accent_from_wallpaper, connections } =
            serde_json::from_slice(&written).expect("an older build reads the whole file");
        assert_eq!(connections.iter().map(|server| (server.id.as_str(), server.name.as_str(), server.url.as_str())).collect::<Vec<_>>(), [("a1", "nas", "http://nas:8080")]);
        assert_eq!((wallpaper, wallpaper_fit, transparent, accent, custom_accent, accent_from_wallpaper), (None, WallpaperFit::Tile, false, AccentColor::Rose, None, true));
        let json: serde_json::Value = serde_json::from_slice(&written).unwrap();
        assert_eq!(json["connections"], serde_json::json!([{"id": "a1", "name": "nas", "url": "http://nas:8080"}]), "servers only, in the old shape");
    }

    #[test]
    fn google_drives_round_trip_and_files_from_before_load_unchanged() {
        let settings = with_a_google_drive();
        let again: DesktopSettings = serde_json::from_slice(&settings.encode().unwrap()).unwrap();
        assert_eq!((&again.connections, &again.google_drives, again.accent), (&settings.connections, &settings.google_drives, AccentColor::Rose));
        let before: DesktopSettings = serde_json::from_str(r#"{"accent":"green","connections":[{"id":"a1","name":"nas","url":"http://nas:8080"}]}"#).unwrap();
        assert_eq!((before.connections, before.google_drives, before.accent), (settings.connections, Vec::new(), AccentColor::Green));
    }

    #[test]
    fn a_settings_file_from_before_the_card_counts_as_answered() {
        let earlier: DesktopSettings = serde_json::from_str(r#"{"accent":"green","connections":[{"id":"a1","name":"nas","url":"http://nas:8080"}]}"#).unwrap();
        assert_eq!(earlier.starting_point, StartingPoint::Answered);
        let unanswered = DesktopSettings { starting_point: StartingPoint::Unanswered, ..DesktopSettings::default() };
        let written: serde_json::Value = serde_json::from_slice(&unanswered.encode().unwrap()).unwrap();
        assert_eq!(written["starting_point"], "unanswered");
        // Reset to defaults keeps the card away.
        assert_eq!(DesktopSettings::default().starting_point, StartingPoint::Answered);
    }

    #[test]
    fn rclone_locations_round_trip_beside_older_files_and_need_a_remote_name() {
        let settings = DesktopSettings { rclone_drives: vec![RcloneLocation { id: "r1".into(), remote: "Personal Drive".into() }], ..with_a_google_drive() };
        let written = settings.encode().unwrap();
        let again: DesktopSettings = serde_json::from_slice(&written).unwrap();
        assert_eq!((&again.rclone_drives, &again.google_drives), (&settings.rclone_drives, &settings.google_drives));
        let old: OldDesktopSettings = serde_json::from_slice(&written).expect("an older build reads the whole file");
        assert_eq!(old.connections.len(), 1);
        let json: serde_json::Value = serde_json::from_slice(&written).unwrap();
        assert_eq!(json["rclone_drives"], serde_json::json!([{"id": "r1", "remote": "Personal Drive"}]), "only the remote's name");
        for remote in ["", "a,b", "a:b", " x"] {
            assert!(validate_rclone_location(&RcloneLocation { id: "r1".into(), remote: remote.into() }).is_err(), "{remote:?}");
        }
    }

    #[test]
    fn a_google_drive_needs_an_account_and_a_client() {
        let drive = |email: &str, client: &str| DriveConnection { id: "g1".into(), account_email: email.into(), client_id: client.into() };
        assert!(validate_drive_connection(&drive("ann@example.com", "any-client-id")).is_ok());
        assert!(validate_drive_connection(&drive("ann", "id")).is_err());
        assert!(validate_drive_connection(&drive("ann@example.com", "")).is_err());
        assert!(validate_drive_connection(&drive("ann@example.com", "two words")).is_err());
    }

    fn photos() -> BucketConnection {
        BucketConnection { id: "b1".into(), service: crate::s3::Service::R2 { account_id: "0123abcd".into() }, bucket: "photos".into(), folder: "2024".into(), access_key_id: "AKID".into() }
    }

    #[test]
    fn a_bucket_round_trips_in_its_own_field_that_older_builds_skip() {
        let settings = DesktopSettings { buckets: vec![photos()], ..with_a_google_drive() };
        let written = settings.encode().unwrap();
        let old: OldDesktopSettings = serde_json::from_slice(&written).expect("an older build reads the whole file");
        assert_eq!(old.connections.len(), 1, "servers stay in the old shape");
        let json: serde_json::Value = serde_json::from_slice(&written).unwrap();
        assert_eq!(
            json["buckets"],
            serde_json::json!([{"id": "b1", "service": {"kind": "r2", "account_id": "0123abcd"}, "bucket": "photos", "folder": "2024", "access_key_id": "AKID"}]),
            "no secret is written"
        );
        let again: DesktopSettings = serde_json::from_slice(&written).unwrap();
        assert_eq!(again.buckets, [photos()]);
    }

    #[test]
    fn a_bucket_needs_a_place_a_name_and_a_key_id() {
        assert!(validate_bucket_connection(&photos()).is_ok());
        for broken in [
            BucketConnection { bucket: "a/b".into(), ..photos() },
            BucketConnection { access_key_id: "two words".into(), ..photos() },
            BucketConnection { folder: "../up".into(), ..photos() },
            BucketConnection { service: crate::s3::Service::Other { endpoint: "nas".into(), region: String::new() }, ..photos() },
        ] {
            assert!(validate_bucket_connection(&broken).is_err(), "{broken:?}");
        }
        assert!(validate_bucket_folder("/photos/2024/").is_ok());
    }
}
