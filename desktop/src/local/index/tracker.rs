//! LocalSearch (Tracker 3), the index GNOME and other desktops keep, asked
//! over D-Bus as Nautilus asks it: SPARQL on the Files miner's endpoint,
//! with the results written into a pipe (`cursor.rs`). BoxBox never starts
//! the miner: a desktop that does not run it is left as it is, and the
//! callers walk instead. Every call blocks, so make it off the UI thread.

use std::collections::HashMap;
use std::io::Read as _;
use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{anyhow, Context as _, Result};
use chrono::NaiveDateTime;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{Fd, Value};

use super::{Media, State, WordHit};
use crate::catalog::search::{marked_spans, Span};
use crate::catalog::Kind;

const MINER: &str = "org.freedesktop.Tracker3.Miner.Files";
const ENDPOINT_PATH: &str = "/org/freedesktop/Tracker3/Endpoint";
const ENDPOINT: &str = "org.freedesktop.Tracker3.Endpoint";
const MINER_PATH: &str = "/org/freedesktop/Tracker3/Miner/Files";
const MINER_INTERFACE: &str = "org.freedesktop.Tracker3.Miner";

/// Marks around the matched words in a snippet; neither can be in a file's text.
const OPEN: &str = "\u{1}";
const CLOSE: &str = "\u{2}";

/// The most a query's rows may take, so a broken endpoint cannot fill memory.
const MAX_STREAM: u64 = 256 << 20;

fn connection() -> Result<Connection> {
    static SESSION: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();
    let mut session = SESSION.get_or_init(Mutex::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(connection) = session.as_ref() {
        return Ok(connection.clone());
    }
    let connection = Connection::session().context("no session bus")?;
    *session = Some(connection.clone());
    Ok(connection)
}

/// Whether the miner runs, is installed but stopped, or is not installed.
pub fn state() -> State {
    let Ok(connection) = connection() else { return State::Missing };
    let Ok(bus) = zbus::blocking::fdo::DBusProxy::new(&connection) else { return State::Missing };
    let Ok(name) = zbus::names::BusName::try_from(MINER) else { return State::Missing };
    if bus.name_has_owner(name).unwrap_or(false) {
        return State::Running { indexing: !idle(&connection) };
    }
    match bus.list_activatable_names() {
        Ok(names) if names.iter().any(|known| known.as_str() == MINER) => State::Stopped,
        _ => State::Missing,
    }
}

/// Whether the miner has nothing left to read.
fn idle(connection: &Connection) -> bool {
    let status = Proxy::new(connection, MINER, MINER_PATH, MINER_INTERFACE).and_then(|miner| miner.call::<_, _, String>("GetStatus", &()));
    status.is_ok_and(|status| status == "Idle")
}

fn running(connection: &Connection) -> bool {
    let bus = zbus::blocking::fdo::DBusProxy::new(connection);
    let name = zbus::names::BusName::try_from(MINER);
    matches!((bus, name), (Ok(bus), Ok(name)) if bus.name_has_owner(name.clone()).unwrap_or(false))
}

/// Runs `sparql` with its `~name` parameters bound, and returns rows of
/// `columns` values. Refuses when the miner is not running, so asking
/// never starts it.
fn query(sparql: &str, parameters: &[(&str, String)], columns: usize) -> Result<Vec<super::cursor::Row>> {
    let connection = connection()?;
    if !running(&connection) {
        anyhow::bail!("LocalSearch is not running");
    }
    let (reader, writer) = std::io::pipe().context("cannot open a pipe")?;
    let drain = std::thread::Builder::new()
        .name("localsearch rows".into())
        .spawn(move || {
            let mut stream = Vec::new();
            reader.take(MAX_STREAM).read_to_end(&mut stream).map(|_| stream)
        })
        .context("cannot start a thread")?;
    let arguments: HashMap<&str, Value> = parameters.iter().map(|(name, value)| (*name, Value::from(value.as_str()))).collect();
    let endpoint = Proxy::new(&connection, MINER, ENDPOINT_PATH, ENDPOINT)?;
    let answer = endpoint.call::<_, _, Vec<String>>("Query", &(sparql, Fd::from(writer.as_fd()), arguments));
    // The endpoint holds its own copy; the rows end once both are closed.
    drop(writer);
    let stream = drain.join().map_err(|_| anyhow!("the row reader stopped"))?.context("cannot read the rows")?;
    let variables = answer.context("LocalSearch refused the query")?;
    anyhow::ensure!(variables.len() == columns, "LocalSearch answered {} columns", variables.len());
    super::cursor::rows(&stream, columns).map_err(|error| anyhow!("LocalSearch sent {error}"))
}

/// `path` as GLib writes a file URI, which is how the index keeps it:
/// letters, digits and `!$&'()*+,-./:=@_~` as they are, the rest escaped.
pub fn uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"!$&'()*+,-./:=@_~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

fn path(uri: &str) -> Option<PathBuf> {
    crate::os_clipboard::path_from_uri(uri)
}

/// The URI prefix of what lies below `folder`.
fn below(folder: &Path) -> String {
    format!("{}/", uri(folder).trim_end_matches('/'))
}

/// The folders the miner indexes, as it recorded them.
pub fn roots() -> Result<Vec<PathBuf>> {
    let rows = query("SELECT ?url WHERE { GRAPH tracker:FileSystem { ?root a tracker:IndexedFolder ; nie:isStoredAs ?file . ?file nie:url ?url } }", &[], 1)?;
    Ok(rows.into_iter().filter_map(|row| row.into_iter().next().flatten()).filter_map(|url| path(&url)).collect())
}

/// Whether the miner holds everything below `folder`: it lies in an
/// indexed folder that is read through its subfolders, and the miner has
/// finished reading.
pub fn covers(folder: &Path) -> Result<bool> {
    let connection = connection()?;
    if !running(&connection) || !idle(&connection) {
        return Ok(false);
    }
    let Some(root) = roots()?.into_iter().filter(|root| folder.starts_with(root)).max_by_key(|root| root.as_os_str().len()) else { return Ok(false) };
    // A folder indexed alone keeps its subfolders, but not what they hold;
    // one read through holds a subfolder with something in it.
    // Folders are typed in each graph their contents are in, so no graph is named.
    let sparql = "SELECT ?child WHERE { \
        ?rootFile nie:url ~root ; nie:interpretedAs ?root . \
        ?subFile nfo:belongsToContainer ?root ; nie:interpretedAs ?sub . \
        ?sub a nfo:Folder . \
        ?child nfo:belongsToContainer ?sub } LIMIT 1";
    Ok(!query(sparql, &[("root", uri(&root))], 1)?.is_empty())
}

/// Files and folders below `folder` whose names hold every one of `words`
/// (already lower case), as a walk matches them.
pub fn names(folder: &Path, words: &[String], limit: usize) -> Result<Vec<PathBuf>> {
    let filters: String = (0..words.len()).map(|index| format!(" && CONTAINS(LCASE(?name), ~w{index})")).collect();
    let sparql = format!(
        "SELECT ?url WHERE {{ GRAPH tracker:FileSystem {{ ?file a nfo:FileDataObject ; nie:url ?url ; nfo:fileName ?name . \
         FILTER(STRSTARTS(?url, ~below){filters}) }} }} LIMIT {limit}"
    );
    let names: Vec<String> = (0..words.len()).map(|index| format!("w{index}")).collect();
    let mut parameters: Vec<(&str, String)> = vec![("below", below(folder))];
    parameters.extend(names.iter().map(String::as_str).zip(words.iter().cloned()));
    let rows = query(&sparql, &parameters, 1)?;
    Ok(rows.into_iter().filter_map(|row| row.into_iter().next().flatten()).filter_map(|url| path(&url)).filter(|found| found.starts_with(folder)).collect())
}

/// Each word in double quotes, so the index reads them as words and not as
/// its query language; every one must be in the file.
fn phrase(words: &[String]) -> String {
    words.iter().map(|word| format!("\"{}\"", word.replace('"', "\"\""))).collect::<Vec<_>>().join(" ")
}

/// Files below `folder` holding every one of `words` in their text, best
/// first, with the snippet the index cut around them.
pub fn words(folder: &Path, words: &[String], limit: usize) -> Result<Vec<WordHit>> {
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let sparql = format!(
        "SELECT ?url ?snippet WHERE {{ \
           GRAPH ?graph {{ ?content nie:isStoredAs ?file ; fts:match ~match . \
             BIND(fts:rank(?content) AS ?rank) \
             BIND(fts:snippet(?content, '{OPEN}', '{CLOSE}', '…', 16) AS ?snippet) }} \
           GRAPH tracker:FileSystem {{ ?file nie:url ?url . FILTER(STRSTARTS(?url, ~below)) }} \
         }} ORDER BY DESC(?rank) LIMIT {limit}"
    );
    let rows = query(&sparql, &[("match", phrase(words)), ("below", below(folder))], 2)?;
    let mut seen = std::collections::HashSet::new();
    Ok(rows
        .into_iter()
        .filter_map(|mut row| {
            let snippet = row.pop().flatten();
            let real = path(&row.pop().flatten()?)?;
            (real.starts_with(folder) && seen.insert(real.clone())).then(|| WordHit { real, snippet: snippet.map(|text| spans(&text)).unwrap_or_default() })
        })
        .collect())
}

fn spans(snippet: &str) -> Vec<Span> {
    marked_spans(snippet.trim(), OPEN, CLOSE)
}

/// Photos and videos below `folders`, with when they were taken where the
/// index read it.
pub fn media(folders: &[PathBuf], kinds: &[Kind], limit: usize) -> Result<Vec<Media>> {
    let mut found = Vec::new();
    for folder in folders {
        for kind in kinds {
            let (graph, class) = match kind {
                Kind::Image => ("tracker:Pictures", "nfo:Image"),
                Kind::Video => ("tracker:Video", "nmm:Video"),
                _ => continue,
            };
            let sparql = format!(
                "SELECT ?url ?taken ?width ?height ?duration WHERE {{ \
                   GRAPH {graph} {{ ?media a {class} ; nie:isStoredAs ?file . \
                     OPTIONAL {{ ?media nie:contentCreated ?taken }} \
                     OPTIONAL {{ ?media nfo:width ?width }} OPTIONAL {{ ?media nfo:height ?height }} \
                     OPTIONAL {{ ?media nfo:duration ?duration }} }} \
                   GRAPH tracker:FileSystem {{ ?file nie:url ?url . FILTER(STRSTARTS(?url, ~below)) }} \
                 }} LIMIT {limit}"
            );
            for row in query(&sparql, &[("below", below(folder))], 5)? {
                let mut values = row.into_iter();
                let Some(real) = values.next().flatten().and_then(|url| path(&url)) else { continue };
                if !real.starts_with(folder) {
                    continue;
                }
                let taken = values.next().flatten().as_deref().and_then(captured);
                let number = |value: Option<Option<String>>| value.flatten().and_then(|text| text.parse::<f64>().ok());
                let (width, height, duration) = (number(values.next()), number(values.next()), number(values.next()));
                found.push(Media {
                    real,
                    kind: *kind,
                    taken,
                    width: width.map(|width| width as u32),
                    height: height.map(|height| height as u32),
                    duration_ms: duration.map(|seconds| (seconds * 1000.) as u64),
                });
            }
        }
    }
    Ok(found)
}

/// A capture time as the index keeps it, on the clock it was written with.
fn captured(text: &str) -> Option<NaiveDateTime> {
    crate::catalog::parse_wall_clock(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_escape_as_glib_does() {
        assert_eq!(uri(Path::new("/home/a b/ünï (1)+x.jpg")), "file:///home/a%20b/%C3%BCn%C3%AF%20(1)+x.jpg");
        assert_eq!(uri(Path::new("/tmp/50%;#?")), "file:///tmp/50%25%3B%23%3F");
        assert_eq!(path(&uri(Path::new("/home/a b/ü.txt"))).unwrap(), Path::new("/home/a b/ü.txt"));
        assert_eq!(below(Path::new("/home/me")), "file:///home/me/");
    }

    #[test]
    fn words_are_quoted_for_the_index() {
        assert_eq!(phrase(&["tram".into(), "ti\"cket".into()]), r#""tram" "ti""cket""#);
    }

    #[test]
    fn snippets_split_at_the_marks() {
        let found = spans(" A \u{1}tram\u{2} ticket ");
        assert_eq!(found.len(), 3);
        assert!(found[1].matched && found[1].text == "tram");
    }

    /// Against a real LocalSearch on a private session bus, indexing the
    /// fixture `BOXBOX_LOCALSEARCH_FIXTURE` names: `indexed/` read through,
    /// with `docs/receipt.txt` ("…tram ticket…"), `Photos/2024/blue.jpg` and
    /// `Photos/clip.mp4`; and `single/` indexed alone, with `sub/nested.txt`.
    #[test]
    #[ignore = "needs a LocalSearch instance; see desktop/README.md"]
    fn a_live_index_answers() {
        let fixture = PathBuf::from(std::env::var("BOXBOX_LOCALSEARCH_FIXTURE").expect("BOXBOX_LOCALSEARCH_FIXTURE"));
        let (indexed, single) = (fixture.join("indexed"), fixture.join("single"));
        assert!(matches!(state(), State::Running { .. }));
        let roots = roots().unwrap();
        assert!(roots.contains(&indexed) && roots.contains(&single), "{roots:?}");
        assert!(covers(&indexed).unwrap());
        assert!(covers(&indexed.join("docs")).unwrap(), "a subfolder of a folder read through");
        assert!(!covers(&single).unwrap(), "a folder indexed alone does not hold its subfolders");
        assert!(!covers(&fixture).unwrap());
        assert_eq!(names(&indexed, &["receipt".into()], 10).unwrap(), [indexed.join("docs/receipt.txt")]);
        assert_eq!(names(&indexed, &["eceip".into(), ".txt".into()], 10).unwrap().len(), 1, "words match inside names, as a walk does");
        let hits = words(&indexed, &["tram".into(), "ticket".into()], 10).unwrap();
        assert_eq!(hits.iter().map(|hit| hit.real.clone()).collect::<Vec<_>>(), [indexed.join("docs/receipt.txt")]);
        assert!(hits[0].snippet.iter().any(|span| span.matched && span.text.to_lowercase() == "tram"), "{:?}", hits[0].snippet);
        assert!(words(&indexed, &["\"unbalanced".into()], 10).is_ok(), "quotes in a word do not break the query");
        let media = media(std::slice::from_ref(&indexed), &[Kind::Image, Kind::Video], 10).unwrap();
        let mut found: Vec<(PathBuf, Kind)> = media.iter().map(|item| (item.real.clone(), item.kind)).collect();
        found.sort_by(|left, right| left.0.cmp(&right.0));
        assert_eq!(found, [(indexed.join("Photos/2024/blue.jpg"), Kind::Image), (indexed.join("Photos/clip.mp4"), Kind::Video)]);
        assert!(media.iter().find(|item| item.kind == Kind::Video).and_then(|video| video.duration_ms).is_some());
    }
}
