//! Finding rclone and the Google Drive remotes it has. Only rclone 1.67 or
//! later is used, whose Google Drive backend has the `query` command: the
//! version from which the drive commands BoxBox relies on (`copyid`,
//! `show_all_gdocs`, IDs in listings) are all there. Anything older, or no
//! rclone at all, offers nothing and says nothing.

use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

use super::rcd::{Rcd, Refusal};

const OLDEST: (u64, u64) = (1, 67);

/// What rclone on this computer offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// No rclone BoxBox can use: none, one older than 1.67, or one whose
    /// Google Drive backend has no `query` command.
    Nothing,
    /// rclone keeps its settings encrypted, and BoxBox does not ask for the password.
    Locked,
    /// Its Google Drive remotes, in rclone's order.
    Remotes(Vec<Remote>),
}

/// A Google Drive remote that rclone has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Remote {
    pub name: String,
    /// The Drive ID of the folder the remote opens at: its `root_folder_id`,
    /// its shared drive, or Drive's `root` for My Drive.
    pub top: String,
}

/// Where rclone is: on `PATH`, or on Windows where its installers put it.
/// A package manager's launcher is followed to the program it starts, so
/// BoxBox starts, watches and stops rclone itself. Only an rclone that no
/// other user can change is used (`trust`).
pub(crate) fn program() -> Option<PathBuf> {
    find(std::env::var_os("PATH"), &installed())
}

fn find(path: Option<OsString>, installed: &[PathBuf]) -> Option<PathBuf> {
    let name = if cfg!(windows) { "rclone.exe" } else { "rclone" };
    let candidates = path.iter().flat_map(std::env::split_paths).filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)).chain(installed.iter().cloned());
    candidates.filter(|candidate| runnable(candidate)).find_map(usable)
}

/// The program to start for what was found, when it is safe to: its real
/// path, which is what was checked.
fn usable(found: PathBuf) -> Option<PathBuf> {
    #[cfg(windows)]
    let found = unshimmed(found)?;
    super::trust::trusted(&found).map_err(|why| log::info!("not starting {}: {why}", found.display())).ok()
}

fn runnable(path: &std::path::Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else { return false };
    #[cfg(unix)]
    let runnable = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let runnable = true;
    metadata.is_file() && runnable
}

/// winget's and Scoop's links in this user's folders, the folder the zip
/// is usually unpacked to, then Chocolatey's. Anyone may create folders in
/// `C:\ProgramData`, so Chocolatey's is used only when it passes `trust`,
/// as a real install, which only administrators may change, does.
#[cfg(windows)]
fn installed() -> Vec<PathBuf> {
    let under = |variable: &str, rest: &str| std::env::var_os(variable).map(|dir| PathBuf::from(dir).join(rest));
    [
        under("LOCALAPPDATA", r"Microsoft\WinGet\Links\rclone.exe"),
        under("USERPROFILE", r"scoop\shims\rclone.exe"),
        under("ProgramFiles", r"rclone\rclone.exe"),
        under("ProgramData", r"chocolatey\bin\rclone.exe"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(not(windows))]
fn installed() -> Vec<PathBuf> {
    Vec::new()
}

/// The program behind a package manager's launcher: Scoop's shim has a
/// `.shim` file beside it that names it, and Chocolatey's `bin` launcher
/// starts what its `rclone.portable` package unpacked. Anything else is
/// rclone itself. A shim file another user could change names nothing.
#[cfg(any(windows, test))]
fn unshimmed(found: PathBuf) -> Option<PathBuf> {
    let shim = found.with_extension("shim");
    let scoop = if shim.exists() {
        let trusted_shim = match super::trust::trusted(&shim) {
            Ok(real) => real,
            Err(why) => {
                log::info!("not following {}: {why}", shim.display());
                return None;
            }
        };
        std::fs::read_to_string(&trusted_shim).ok().and_then(|text| shim_target(&text))
    } else {
        None
    };
    let real = scoop.or_else(|| chocolatey_target(&found)).filter(|path| path.is_absolute() && runnable(path));
    Some(real.unwrap_or(found))
}

/// The `path = …` line of a Scoop shim file, quoted or not.
#[cfg(any(windows, test))]
fn shim_target(text: &str) -> Option<PathBuf> {
    text.lines().find_map(|line| {
        let (key, value) = line.trim_start_matches('\u{feff}').split_once('=')?;
        (key.trim() == "path").then(|| PathBuf::from(value.trim().trim_matches('"')))
    })
}

/// rclone as Chocolatey unpacks it, for its launcher `<root>\bin\rclone.exe`:
/// `<root>\lib\rclone.portable\tools\rclone-v<version>-windows-<arch>\rclone.exe`.
/// An upgrade removes the older folders.
#[cfg(any(windows, test))]
fn chocolatey_target(found: &std::path::Path) -> Option<PathBuf> {
    let bin = found.parent()?;
    if !bin.file_name()?.to_str()?.eq_ignore_ascii_case("bin") {
        return None;
    }
    let tools = bin.parent()?.join("lib").join("rclone.portable").join("tools");
    let name = found.file_name()?;
    let mut unpacked: Vec<PathBuf> = std::fs::read_dir(tools).ok()?.filter_map(Result::ok).map(|entry| entry.path().join(name)).filter(|path| runnable(path)).collect();
    unpacked.sort();
    unpacked.pop()
}

/// Whether rclone refused because its config is encrypted.
pub(crate) fn locked(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Refusal>().is_some_and(|refusal| refusal.message.contains("unable to decrypt configuration"))
}

/// Asks rclone what it offers. Blocks: rclone starts if it is not running.
pub(crate) fn detect(rcd: &Rcd) -> Result<Found> {
    #[derive(Deserialize)]
    struct Version {
        decomposed: Vec<u64>,
    }
    #[derive(Deserialize)]
    struct Providers {
        providers: Vec<Provider>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Provider {
        name: String,
        #[serde(default)]
        command_help: Option<Vec<Command>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Command {
        name: String,
    }
    #[derive(Deserialize)]
    struct Listed {
        remotes: Vec<String>,
    }
    // An rclone that stops as it starts, saying it cannot decrypt its config, is locked too.
    let version: Version = match rcd.call("core/version", &json!({})) {
        Ok(version) => version,
        Err(error) if locked(&error) => return Ok(Found::Locked),
        Err(error) => return Err(error),
    };
    let recent = match version.decomposed.as_slice() {
        [major, minor, ..] => (*major, *minor) >= OLDEST,
        _ => false,
    };
    if !recent {
        return Ok(Found::Nothing);
    }
    let providers: Providers = rcd.call("config/providers", &json!({}))?;
    let query = providers.providers.iter().filter(|provider| provider.name == "drive").flat_map(|provider| provider.command_help.iter().flatten()).any(|command| command.name == "query");
    if !query {
        return Ok(Found::Nothing);
    }
    let names = match rcd.call::<Listed>("config/listremotes", &json!({})) {
        Ok(listed) => listed.remotes,
        Err(error) if locked(&error) => return Ok(Found::Locked),
        Err(error) => return Err(error),
    };
    let mut remotes = Vec::new();
    for name in names.into_iter().filter(|name| valid_name(name)) {
        match rcd.call::<Section>("config/get", &json!({ "name": name })) {
            Ok(section) => remotes.extend(section.remote(name)),
            Err(error) if locked(&error) => return Ok(Found::Locked),
            Err(error) => return Err(error),
        }
    }
    Ok(Found::Remotes(remotes))
}

/// The settings of a remote that BoxBox reads. Every other one, the token
/// among them, is skipped while the answer is parsed and never kept.
#[derive(Deserialize)]
struct Section {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    root_folder_id: String,
    #[serde(default)]
    team_drive: String,
    #[serde(default)]
    shared_with_me: String,
    #[serde(default)]
    trashed_only: String,
}

impl Section {
    /// The remote, when it is a Google Drive that lists as a tree of folders.
    /// One set to show only what is shared with the account, or only its
    /// trash, has no folders to open by ID.
    fn remote(self, name: String) -> Option<Remote> {
        if self.kind != "drive" || self.shared_with_me == "true" || self.trashed_only == "true" {
            return None;
        }
        let top = match (self.root_folder_id.as_str(), self.team_drive.as_str()) {
            ("", "") => "root".to_string(),
            ("", team) => team.to_string(),
            (folder, _) => folder.to_string(),
        };
        crate::api::drive::valid_id(&top).then_some(Remote { name, top })
    }
}

/// A remote name as rclone allows it: letters, digits, `_ - . + @` and
/// spaces, not starting with `-` or a space, nor ending in a space. So it
/// can start a connection string such as `name,root_folder_id=…:`.
pub(crate) fn valid_name(name: &str) -> bool {
    (1..=200).contains(&name.len())
        && !name.starts_with(['-', ' '])
        && !name.ends_with(' ')
        && name.chars().all(|letter| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.' | '+' | '@' | ' '))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rclone::fake::FakeRclone;

    fn remote(name: &str, top: &str) -> Remote {
        Remote { name: name.into(), top: top.into() }
    }

    #[test]
    fn no_rclone_on_path_is_nothing() {
        let empty = std::env::temp_dir().join(format!("boxbox-no-rclone-{}", std::process::id()));
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(find(Some(empty.clone().into_os_string()), &[]), None);
        assert_eq!(find(None, &[]), None);
        // A relative PATH entry is never searched.
        assert_eq!(find(Some(".".into()), &[]), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let program = empty.join("rclone");
            std::fs::write(&program, "#!/bin/sh\n").unwrap();
            assert_eq!(find(Some(empty.clone().into_os_string()), &[]), None, "a file that cannot run is not rclone");
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&empty, std::fs::Permissions::from_mode(0o755)).unwrap();
            let path = std::env::join_paths([PathBuf::from("/nonexistent"), empty.clone()]).unwrap();
            assert_eq!(find(Some(path.clone()), &[]), Some(program));
            // One in a folder anyone may write to is never started.
            std::fs::set_permissions(&empty, std::fs::Permissions::from_mode(0o777)).unwrap();
            assert_eq!(find(Some(path), &[]), None);
        }
        std::fs::remove_dir_all(&empty).unwrap();
    }

    /// A file at `path` that `runnable` accepts.
    fn program_at(path: &std::path::Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }

    #[test]
    fn scoop_shim_files_name_their_program() {
        let quoted = "path = \"C:\\Users\\ann\\scoop\\apps\\rclone\\current\\rclone.exe\"\r\n";
        assert_eq!(shim_target(quoted), Some(PathBuf::from(r"C:\Users\ann\scoop\apps\rclone\current\rclone.exe")));
        // Older Scoop wrote it unquoted, and a file may start with a byte order mark.
        assert_eq!(shim_target("\u{feff}path = C:\\scoop\\apps\\rclone\\1.76.1\\rclone.exe\nargs = -v\n"), Some(PathBuf::from(r"C:\scoop\apps\rclone\1.76.1\rclone.exe")));
        assert_eq!(shim_target("args = path = elsewhere\n"), None);
        assert_eq!(shim_target(""), None);
    }

    #[test]
    fn a_package_managers_launcher_leads_to_rclone_itself() {
        let dir = crate::api::drive::files_test::Scratch::new();
        // Scoop: shims\rclone.exe, and rclone.shim beside it.
        let (scoop, shim) = (dir.0.join("scoop/apps/rclone/current/rclone.exe"), dir.0.join("scoop/shims/rclone.exe"));
        program_at(&scoop);
        program_at(&shim);
        let shim_file = dir.0.join("scoop/shims/rclone.shim");
        std::fs::write(&shim_file, format!("path = \"{}\"\r\n", scoop.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            for folder in [dir.0.as_path(), &dir.0.join("scoop"), &dir.0.join("scoop/shims"), &dir.0.join("scoop/apps"), &dir.0.join("scoop/apps/rclone"), &dir.0.join("scoop/apps/rclone/current")] {
                std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            std::fs::set_permissions(&shim_file, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        assert_eq!(unshimmed(shim.clone()), Some(scoop.clone()));
        // Chocolatey: bin\rclone.exe, and the zip unpacked under its package's tools folder.
        let (chocolatey, launcher) = (dir.0.join("chocolatey/lib/rclone.portable/tools/rclone-v1.76.1-windows-amd64/rclone.exe"), dir.0.join("chocolatey/bin/rclone.exe"));
        program_at(&chocolatey);
        program_at(&launcher);
        std::fs::write(dir.0.join("chocolatey/lib/rclone.portable/tools/README.txt"), "").unwrap();
        assert_eq!(unshimmed(launcher), Some(chocolatey));
        // rclone itself, or a shim whose program went, is used as it is.
        let plain = dir.0.join("rclone/rclone.exe");
        program_at(&plain);
        assert_eq!(unshimmed(plain.clone()), Some(plain));
        std::fs::remove_file(&scoop).unwrap();
        assert_eq!(unshimmed(shim.clone()), Some(shim.clone()));
        // A shim file another user could change names nothing.
        #[cfg(unix)]
        {
            program_at(&scoop);
            std::fs::set_permissions(dir.0.join("scoop/shims/rclone.shim"), std::os::unix::fs::PermissionsExt::from_mode(0o666)).unwrap();
            assert_eq!(unshimmed(shim), None);
        }
    }

    #[test]
    fn two_google_drive_remotes_are_found_and_nothing_else() {
        let rclone = FakeRclone::new();
        rclone.set_remotes(vec![
            ("Personal Drive", json!({"type": "drive", "token": "{\"access_token\":\"secret\"}"})),
            ("photos", json!({"type": "s3"})),
            ("work", json!({"type": "drive", "team_drive": "0ABCteam"})),
            ("shared", json!({"type": "drive", "shared_with_me": "true"})),
            ("scoped", json!({"type": "drive", "root_folder_id": "fDocs", "team_drive": "0ABCteam"})),
            ("bad,name", json!({"type": "drive"})),
        ]);
        let found = detect(&rclone.rcd()).unwrap();
        assert_eq!(found, Found::Remotes(vec![remote("Personal Drive", "root"), remote("work", "0ABCteam"), remote("scoped", "fDocs")]));
        // Only reads: never config/create, update, delete or a password.
        assert_eq!(rclone.paths(), ["core/pid", "core/version", "config/providers", "config/listremotes", "config/get", "config/get", "config/get", "config/get", "config/get"]);
    }

    #[test]
    fn an_old_rclone_or_one_without_query_offers_nothing() {
        let old = FakeRclone::new();
        old.set_version([1, 66, 0]);
        assert_eq!(detect(&old.rcd()).unwrap(), Found::Nothing);
        assert_eq!(old.paths(), ["core/pid", "core/version"], "remotes are not even listed");
        let newer = FakeRclone::new();
        newer.set_version([2, 0, 0]);
        assert!(matches!(detect(&newer.rcd()).unwrap(), Found::Remotes(_)));
        let no_query = FakeRclone::new();
        no_query.without_query();
        assert_eq!(detect(&no_query.rcd()).unwrap(), Found::Nothing);
    }

    #[test]
    fn an_rclone_that_dies_at_its_encrypted_config_is_locked_too() {
        let rclone = FakeRclone::new();
        rclone.die_at_locked_config();
        assert_eq!(detect(&rclone.rcd()).unwrap(), Found::Locked);
        assert_eq!(rclone.paths(), ["core/pid", "core/version", "config/providers", "config/listremotes", "core/pid", "config/listremotes"], "the call is made once more, on a new start");
    }

    /// A real process that stops as it starts, whose last words arrive after it has exited.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_rclone_that_exits_at_its_encrypted_config_says_so() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = crate::api::drive::files_test::Scratch::new();
        let program = dir.0.join("rclone");
        let said = r#"2026/12/25 06:11:09 Failed to load config file "/home/ann/.config/rclone/rclone.conf": unable to decrypt configuration and not allowed to ask for password - set RCLONE_CONFIG_PASS to your configuration password"#;
        std::fs::write(&program, format!("#!/bin/sh\necho '{said}' >&2\nexit 1\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        for _ in 0..5 {
            assert_eq!(detect(&Rcd::new(Box::new(super::super::rcd::Program(program.clone())))).unwrap(), Found::Locked);
        }
    }

    #[test]
    fn an_encrypted_config_is_locked_and_asks_for_nothing() {
        let rclone = FakeRclone::new();
        rclone.lock();
        assert_eq!(detect(&rclone.rcd()).unwrap(), Found::Locked);
        assert_eq!(rclone.paths().last().map(String::as_str), Some("config/listremotes"));
    }

    #[test]
    fn remote_names_are_rclones() {
        for name in ["Personal Drive", "gdrive", "ann@example.com", "a.b+c_d-e", "Été"] {
            assert!(valid_name(name), "{name}");
        }
        for name in ["", "-x", " x", "x ", "a,b", "a:b", "a=b", "a'b", "a/b"] {
            assert!(!valid_name(name), "{name:?}");
        }
    }
}
