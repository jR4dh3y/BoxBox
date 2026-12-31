//! Windows Search, the index Explorer searches, asked through its OLE DB
//! provider with Windows Search SQL as Microsoft's samples do: the
//! SystemIndex catalog's connection string from `ISearchQueryHelper`, a
//! command per question, and rows read through an accessor. BoxBox never
//! starts or changes the service. Windows Search keeps no snippets, so
//! files found by their words come without one. Every call blocks.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context as _, Result};
use chrono::NaiveDateTime;
use windows::core::{Interface, GUID, HSTRING, IUnknown, PCWSTR};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Search::{
    CSearchManager, IAccessor, ICommand, ICommandText, IDBCreateCommand, IDBCreateSession, IDBInitialize, IDataInitialize, IRowset, ISearchCatalogManager,
    ISearchManager, DBACCESSOR_ROWDATA, DBBINDING, DBMEMOWNER_CLIENTOWNED, DBPARAMIO_NOTPARAM, DBPART_LENGTH, DBPART_STATUS, DBPART_VALUE, DBSTATUS_S_OK,
    DBTYPE_FILETIME, DBTYPE_R8, DBTYPE_UI8, DBTYPE_WSTR, HACCESSOR, MSDAINITIALIZE,
};

use crate::local::index::{Media, State, WordHit};
use crate::catalog::Kind;

/// `DBGUID_DEFAULT`: the provider's own SQL dialect.
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);

/// The longest path a row holds, in UTF-16 units; a longer one is left out.
const PATH_UNITS: usize = 1024;

/// COM for this thread, as long as the guard lives. GPUI's background
/// threads are already in the multithreaded apartment; this joins it.
struct Com(bool);

impl Com {
    fn enter() -> Self {
        // SAFETY: no reserved pointer; balanced by Drop when it succeeded.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: pairs the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

fn catalog() -> Result<ISearchCatalogManager> {
    // SAFETY: plain COM activation of the Search Manager and its catalog.
    unsafe {
        let manager: ISearchManager = CoCreateInstance(&CSearchManager, None, CLSCTX_LOCAL_SERVER).context("Windows Search is not installed")?;
        manager.GetCatalog(&HSTRING::from("SystemIndex")).context("Windows Search is not running")
    }
}

pub fn state() -> State {
    let _com = Com::enter();
    // SAFETY: CoCreateInstance only; the manager is released when dropped.
    let installed = unsafe { CoCreateInstance::<_, ISearchManager>(&CSearchManager, None, CLSCTX_LOCAL_SERVER) }.is_ok();
    match catalog() {
        Ok(catalog) => State::Running { indexing: indexing(&catalog) },
        Err(_) if installed => State::Stopped,
        Err(_) => State::Missing,
    }
}

/// Whether the service still has items waiting to be read.
fn indexing(catalog: &ISearchCatalogManager) -> bool {
    let (mut incremental, mut queue, mut high) = (0i32, 0i32, 0i32);
    // SAFETY: three out-parameters the call fills.
    let counted = unsafe { catalog.NumberOfItemsToIndex(&mut incremental, &mut queue, &mut high) };
    counted.is_ok() && incremental + queue + high > 0
}

/// A folder as the crawl scope names it.
fn scope_url(folder: &Path) -> String {
    format!("file:///{}", folder.display())
}

/// A string inside single quotes in Windows Search SQL.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The SCOPE restriction for what lies below `folder`.
fn scope(folder: &Path) -> String {
    format!("SCOPE={}", quoted(&format!("file:{}", folder.display().to_string().replace('\\', "/"))))
}

/// `word` inside a LIKE pattern, its own `%`, `_` and `[` taken literally.
fn like(word: &str) -> String {
    let literal: String = word.chars().map(|ch| match ch {
        '%' | '_' | '[' => format!("[{ch}]"),
        _ => ch.to_string(),
    }).collect();
    quoted(&format!("%{literal}%"))
}

/// The folders Windows Search reads that BoxBox's places hold: the user's
/// libraries, where the crawl scope includes them.
pub fn roots() -> Result<Vec<PathBuf>> {
    let _com = Com::enter();
    let catalog = catalog()?;
    // SAFETY: COM calls on interfaces this thread holds.
    let scope = unsafe { catalog.GetCrawlScopeManager() }?;
    let folders = crate::windows::user_folders();
    Ok(folders.into_iter().filter(|folder| unsafe { scope.IncludedInCrawlScope(&HSTRING::from(scope_url(folder))) }.is_ok_and(|included| included.as_bool())).collect())
}

pub fn covers(folder: &Path) -> Result<bool> {
    let _com = Com::enter();
    let catalog = catalog()?;
    if indexing(&catalog) {
        return Ok(false);
    }
    // SAFETY: COM calls on interfaces this thread holds.
    let included = unsafe { catalog.GetCrawlScopeManager()?.IncludedInCrawlScope(&HSTRING::from(scope_url(folder)))? };
    Ok(included.as_bool())
}

pub fn names(folder: &Path, words: &[String], limit: usize) -> Result<Vec<PathBuf>> {
    let filters: String = words.iter().map(|word| format!(" AND System.FileName LIKE {}", like(word))).collect();
    let sql = format!("SELECT TOP {limit} System.ItemPathDisplay FROM SystemIndex WHERE {}{filters}", scope(folder));
    let rows = query(&sql, &[Bind::Text])?;
    Ok(rows.into_iter().filter_map(|row| row.into_iter().next().and_then(Value::text)).map(PathBuf::from).filter(|found| found.starts_with(folder)).collect())
}

pub fn words(folder: &Path, words: &[String], limit: usize) -> Result<Vec<WordHit>> {
    if words.is_empty() {
        return Ok(Vec::new());
    }
    // Each word a phrase; a double quote cannot be written inside one.
    let terms: Vec<String> = words.iter().map(|word| format!("\"{}\"", word.replace('"', ""))).collect();
    let sql = format!(
        "SELECT TOP {limit} System.ItemPathDisplay FROM SystemIndex WHERE {} AND CONTAINS(*, {}) ORDER BY System.Search.Rank DESC",
        scope(folder),
        quoted(&terms.join(" AND "))
    );
    let rows = query(&sql, &[Bind::Text])?;
    Ok(rows
        .into_iter()
        .filter_map(|row| row.into_iter().next().and_then(Value::text))
        .map(PathBuf::from)
        .filter(|found| found.starts_with(folder))
        .map(|real| WordHit { real, snippet: Vec::new() })
        .collect())
}

pub fn media(folders: &[PathBuf], kinds: &[Kind], limit: usize) -> Result<Vec<Media>> {
    let mut found = Vec::new();
    for folder in folders {
        for kind in kinds {
            let (word, taken) = match kind {
                Kind::Image => ("picture", "System.Photo.DateTaken"),
                Kind::Video => ("video", "System.Media.DateEncoded"),
                _ => continue,
            };
            let sql = format!(
                "SELECT TOP {limit} System.ItemPathDisplay, {taken}, System.Image.HorizontalSize, System.Image.VerticalSize, System.Media.Duration \
                 FROM SystemIndex WHERE {} AND System.Kind = '{word}'",
                scope(folder)
            );
            for row in query(&sql, &[Bind::Text, Bind::FileTime, Bind::Number, Bind::Number, Bind::Count])? {
                let mut values = row.into_iter();
                let Some(real) = values.next().and_then(Value::text).map(PathBuf::from) else { continue };
                if !real.starts_with(folder) {
                    continue;
                }
                let taken = values.next().and_then(Value::time);
                let (width, height) = (values.next().and_then(Value::number), values.next().and_then(Value::number));
                // 100-nanosecond units.
                let duration = values.next().and_then(Value::count).map(|ticks| ticks / 10_000);
                found.push(Media { real, kind: *kind, taken, width: width.map(|width| width as u32), height: height.map(|height| height as u32), duration_ms: duration });
            }
        }
    }
    Ok(found)
}

/// How a column is read into the row buffer.
#[derive(Clone, Copy)]
enum Bind {
    Text,
    FileTime,
    Number,
    Count,
}

impl Bind {
    fn bytes(self) -> usize {
        match self {
            Self::Text => PATH_UNITS * 2,
            Self::FileTime | Self::Number | Self::Count => 8,
        }
    }

    fn kind(self) -> u16 {
        let kind = match self {
            Self::Text => DBTYPE_WSTR.0,
            Self::FileTime => DBTYPE_FILETIME.0,
            Self::Number => DBTYPE_R8.0,
            Self::Count => DBTYPE_UI8.0,
        };
        kind as u16
    }
}

enum Value {
    Missing,
    Text(String),
    Bits(u64),
}

impl Value {
    fn text(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    fn number(self) -> Option<f64> {
        match self {
            Self::Bits(bits) => Some(f64::from_bits(bits)).filter(|number| number.is_finite() && *number > 0.),
            _ => None,
        }
    }

    fn count(self) -> Option<u64> {
        match self {
            Self::Bits(bits) => Some(bits),
            _ => None,
        }
    }

    /// A FILETIME, in UTC as Windows keeps it, on this computer's clock.
    fn time(self) -> Option<NaiveDateTime> {
        let Self::Bits(ticks) = self else { return None };
        const UNIX_EPOCH: u64 = 116_444_736_000_000_000;
        let seconds = i64::try_from(ticks.checked_sub(UNIX_EPOCH)? / 10_000_000).ok()?;
        chrono::DateTime::from_timestamp(seconds, 0).map(|date| date.with_timezone(&chrono::Local).naive_local())
    }
}

/// Each column's status, length and value, one after another, aligned to 8.
struct Layout {
    offsets: Vec<(usize, usize, usize)>,
    size: usize,
}

impl Layout {
    fn of(columns: &[Bind]) -> Self {
        let mut size = 0;
        let offsets = columns
            .iter()
            .map(|column| {
                let (status, length, value) = (size, size + 8, size + 16);
                size = value + column.bytes().next_multiple_of(8);
                (status, length, value)
            })
            .collect();
        Self { offsets, size }
    }
}

/// Runs `sql` and reads `columns` from each row.
fn query(sql: &str, columns: &[Bind]) -> Result<Vec<Vec<Value>>> {
    let _com = Com::enter();
    let catalog = catalog()?;
    let layout = Layout::of(columns);
    // SAFETY: the OLE DB sequence Microsoft documents: a data source from
    // the catalog's connection string, a session, a command, a rowset, and
    // an accessor whose bindings point into `buffer`, which outlives every
    // GetData call and is laid out as the bindings say.
    unsafe {
        let helper = catalog.GetQueryHelper()?;
        let connection = helper.ConnectionString()?;
        let initialize: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)?;
        let mut source: Option<IUnknown> = None;
        let opened = initialize.GetDataSource(None, CLSCTX_INPROC_SERVER.0, PCWSTR(connection.0), &IDBInitialize::IID, &mut source);
        CoTaskMemFree(Some(connection.0.cast()));
        opened?;
        let source: IDBInitialize = source.context("Windows Search gave no data source")?.cast()?;
        source.Initialize()?;
        let session = source.cast::<IDBCreateSession>()?.CreateSession(None, &IDBCreateCommand::IID)?;
        let command: ICommandText = session.cast::<IDBCreateCommand>()?.CreateCommand(None, &ICommandText::IID)?.cast()?;
        command.SetCommandText(&DBGUID_DEFAULT, &HSTRING::from(sql))?;
        let mut rowset: Option<IUnknown> = None;
        command.cast::<ICommand>()?.Execute(None, &IRowset::IID, None, None, Some(&mut rowset))?;
        let rowset: IRowset = rowset.context("Windows Search gave no rows")?.cast()?;
        let accessor: IAccessor = rowset.cast()?;
        let bindings: Vec<DBBINDING> = columns
            .iter()
            .zip(&layout.offsets)
            .enumerate()
            .map(|(index, (column, (status, length, value)))| DBBINDING {
                iOrdinal: index + 1,
                obValue: *value,
                obLength: *length,
                obStatus: *status,
                pTypeInfo: std::mem::ManuallyDrop::new(None),
                pObject: std::ptr::null_mut(),
                pBindExt: std::ptr::null_mut(),
                dwPart: (DBPART_VALUE.0 | DBPART_LENGTH.0 | DBPART_STATUS.0) as u32,
                dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
                eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
                cbMaxLen: column.bytes(),
                dwFlags: 0,
                wType: column.kind(),
                bPrecision: 0,
                bScale: 0,
            })
            .collect();
        let mut handle = HACCESSOR::default();
        accessor.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, bindings.len(), bindings.as_ptr(), layout.size, &mut handle, None)?;
        let rows = read_rows(&rowset, handle, columns, &layout);
        let _ = accessor.ReleaseAccessor(handle, None);
        rows
    }
}

/// # Safety
/// `handle` is an accessor of `rowset` whose bindings follow `layout`.
unsafe fn read_rows(rowset: &IRowset, handle: HACCESSOR, columns: &[Bind], layout: &Layout) -> Result<Vec<Vec<Value>>> {
    let mut rows = Vec::new();
    let mut buffer = vec![0u64; layout.size.div_ceil(8)];
    loop {
        let mut row = 0usize;
        let mut obtained = 0usize;
        let mut rows_at: *mut usize = &mut row;
        // SAFETY: one row into `row`; the provider writes through `rows_at`.
        unsafe { rowset.GetNextRows(0, 0, &mut obtained, std::slice::from_mut(&mut rows_at)) }.map_err(|error| anyhow!("Windows Search stopped reading rows: {error}"))?;
        if obtained == 0 {
            return Ok(rows);
        }
        buffer.fill(0);
        // SAFETY: `buffer` holds `layout.size` bytes, as the accessor writes.
        let read = unsafe { rowset.GetData(row, handle, buffer.as_mut_ptr().cast()) };
        if read.is_ok() {
            let bytes: &[u8] = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), layout.size) };
            rows.push(columns.iter().zip(&layout.offsets).map(|(column, offsets)| value(bytes, *column, *offsets)).collect());
        }
        // SAFETY: releases the one row fetched above.
        let _ = unsafe { rowset.ReleaseRows(1, &row, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut()) };
    }
}

fn value(bytes: &[u8], column: Bind, (status, length, value): (usize, usize, usize)) -> Value {
    let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or_default());
    if word(status) as u32 != DBSTATUS_S_OK.0 as u32 {
        return Value::Missing;
    }
    match column {
        Bind::Text => {
            let units = (word(length) as usize / 2).min(PATH_UNITS);
            let text: Vec<u16> = bytes[value..value + units * 2].chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
            String::from_utf16(&text).map_or(Value::Missing, Value::Text)
        }
        Bind::FileTime | Bind::Number | Bind::Count => Value::Bits(word(value)),
    }
}
