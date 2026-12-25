//! Whether a program found on this computer is safe to start. BoxBox runs
//! rclone as whoever opens the Google Drive screen, so a program another
//! user could put in place, or swap, would run as that person. It is safe
//! when nobody but the system, administrators and this user can change it,
//! add anything beside it (such as a library it would load), or take away
//! a folder on the way to it.

use std::path::{Path, PathBuf};

/// What anyone but the system, administrators and this user may do to one
/// file or folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Others {
    /// Write, delete or rename it, or change its owner or permissions.
    pub change: bool,
    /// Create files or folders in it.
    pub add: bool,
    /// Delete or rename what is in it, theirs or not.
    pub remove: bool,
}

/// Who may change one file or folder on the way to a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Guard {
    /// Its owner is the system, administrators, TrustedInstaller or this user.
    pub trusted_owner: bool,
    pub others: Others,
}

/// Where a file or folder is on the way to a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Program,
    /// The folder the program is in, where nothing may be added beside it.
    Folder,
    /// A folder further up, which others may add to, as everyone may to
    /// `C:\ProgramData` or `/tmp`, as long as they cannot take away what is in it.
    Above,
}

fn safe(step: Step, guard: Guard) -> bool {
    let Guard { trusted_owner, others } = guard;
    trusted_owner && !others.change && !others.remove && !(step == Step::Folder && others.add)
}

/// The first file or folder on the way to `program` that is not safe, as
/// `guard` reads each one; `None` when every one is. One that cannot be read is not safe.
fn unsafe_step<'a>(program: &'a Path, guard: &impl Fn(&Path) -> Option<Guard>) -> Option<&'a Path> {
    if !guard(program).is_some_and(|read| safe(Step::Program, read)) {
        return Some(program);
    }
    program.parent().and_then(|folder| unsafe_folder(folder, guard))
}

/// As `unsafe_step`, from the folder a program is in.
fn unsafe_folder<'a>(folder: &'a Path, guard: &impl Fn(&Path) -> Option<Guard>) -> Option<&'a Path> {
    let steps = std::iter::once((folder, Step::Folder)).chain(folder.ancestors().skip(1).map(|path| (path, Step::Above)));
    steps.map(|(path, step)| (path, guard(path).is_some_and(|read| safe(step, read)))).find(|(_, safe)| !safe).map(|(path, _)| path)
}

/// The program to start for what was found: its real path, once neither
/// it nor a folder on the way to it can be changed by anyone else, so it
/// is still what was checked when it starts; else why not. A link must lead
/// to a program of its own name, so one that others can point elsewhere
/// cannot start another program.
pub(super) fn trusted(found: &Path) -> Result<PathBuf, String> {
    let real = std::fs::canonicalize(found).map_err(|_| "it cannot be found".to_string())?;
    let real = launchable(real);
    let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().to_lowercase());
    if name(&real) != name(found) {
        return Err(format!("it leads to {}", real.display()));
    }
    match unsafe_step(&real, &guard) {
        Some(path) => Err(format!("{} can be changed by other users", path.display())),
        None => Ok(real),
    }
}

/// A real path as Windows starts programs from: without the `\\?\` that
/// canonical paths carry, which `C:\…` does not need.
#[cfg(windows)]
fn launchable(real: PathBuf) -> PathBuf {
    match real.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => real,
    }
}

#[cfg(not(windows))]
fn launchable(real: PathBuf) -> PathBuf {
    real
}

/// Whether `path`'s POSIX access list grants write access to anyone other than
/// root, `me`, or a private group. Fails closed on unexpected xattr errors or
/// unreadable ACL blobs.
#[cfg(target_os = "linux")]
fn acl_allows_other_write(path: &Path, me: u32, owning_gid: u32) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return true };
    let attr = c"system.posix_acl_access";
    // SAFETY: both pointers are NUL-terminated; size 0 queries byte length.
    let size = unsafe { libc::getxattr(c_path.as_ptr(), attr.as_ptr(), std::ptr::null_mut(), 0) };
    if size < 0 {
        return !matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ENODATA | libc::ENOTSUP));
    }
    let Ok(len) = usize::try_from(size) else { return true };
    if len == 0 || len > 64 * 1024 {
        return true;
    }
    let mut bytes = vec![0u8; len];
    // SAFETY: `bytes` holds `len` writable bytes.
    let read = unsafe { libc::getxattr(c_path.as_ptr(), attr.as_ptr(), bytes.as_mut_ptr().cast(), bytes.len()) };
    if read < 0 || read as usize > bytes.len() {
        return true;
    }
    parse_posix_acl_other_write(&bytes[..read as usize], me, owning_gid, accounts::private_group)
}

/// Parses Linux's `posix_acl_xattr_header` + `posix_acl_xattr_entry` blob and
/// reports whether any entry allows write access to another user or non-private group.
#[cfg(target_os = "linux")]
fn parse_posix_acl_other_write(bytes: &[u8], me: u32, owning_gid: u32, is_private_group: impl Fn(u32) -> bool) -> bool {
    const VERSION: u32 = 2;
    const USER_OBJ: u16 = 0x01;
    const USER: u16 = 0x02;
    const GROUP_OBJ: u16 = 0x04;
    const GROUP: u16 = 0x08;
    const MASK: u16 = 0x10;
    const OTHER: u16 = 0x20;
    const WRITE: u16 = 0x02;
    if bytes.len() < 4 || !(bytes.len() - 4).is_multiple_of(8) {
        return true;
    }
    let version = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if version != VERSION {
        return true;
    }
    let entries: Vec<(u16, u16, u32)> = bytes[4..]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| {
            let tag = u16::from_ne_bytes([chunk[0], chunk[1]]);
            let perm = u16::from_ne_bytes([chunk[2], chunk[3]]);
            let id = u32::from_ne_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            (tag, perm, id)
        })
        .collect();
    let mask = entries.iter().find(|(tag, _, _)| *tag == MASK).map_or(0o7, |(_, perm, _)| *perm);
    entries.into_iter().any(|(tag, perm, id)| match tag {
        USER_OBJ | MASK => false,
        OTHER => perm & WRITE != 0,
        USER => id != 0 && id != me && (perm & mask & WRITE != 0),
        GROUP_OBJ => (perm & mask & WRITE != 0) && !is_private_group(owning_gid),
        GROUP => (perm & mask & WRITE != 0) && !is_private_group(id),
        _ => true,
    })
}

#[cfg(all(unix, not(target_os = "linux")))]
fn acl_allows_other_write(_: &Path, _: u32, _: u32) -> bool {
    false
}

/// Who may change `path`, from its owner, mode and POSIX ACL. Group write counts
/// unless the group is this user's private one and no ACL grants another writer.
#[cfg(unix)]
fn guard(path: &Path) -> Option<Guard> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = std::fs::metadata(path).ok()?;
    // SAFETY: geteuid cannot fail and has no side effects.
    let me = unsafe { libc::geteuid() };
    let mode = metadata.mode();
    let writes = mode & 0o002 != 0
        || (mode & 0o020 != 0 && !accounts::private_group(metadata.gid()))
        || (mode & 0o020 != 0 && acl_allows_other_write(path, me, metadata.gid()));
    let folder = metadata.is_dir();
    // In a sticky folder, such as /tmp, only an entry's owner may remove it.
    let sticky = mode & 0o1000 != 0;
    let others = Others { change: writes && !folder, add: writes && folder, remove: writes && folder && !sticky };
    Some(Guard { trusted_owner: metadata.uid() == 0 || metadata.uid() == me, others })
}

/// Accounts and groups, as the system's user database lists them.
#[cfg(unix)]
mod accounts {
    use std::ffi::CStr;
    use std::sync::Mutex;

    #[derive(Clone, Debug)]
    pub(super) struct Account {
        pub name: Vec<u8>,
        pub uid: u32,
        /// Its primary group.
        pub gid: u32,
    }

    pub(super) struct Group {
        pub name: Vec<u8>,
        pub members: Vec<Vec<u8>>,
    }

    /// Whether group `gid` is `me`'s private group, so that only `me` may
    /// write through it: named after `me`, its primary group, with no
    /// member but `me`, and no other account's primary group.
    pub(super) fn is_private(gid: u32, me: &Account, group: &Group, accounts: &[Account]) -> bool {
        gid == me.gid && group.name == me.name && group.members.iter().all(|member| *member == me.name) && accounts.iter().all(|account| account.gid != gid || account.uid == me.uid)
    }

    /// `is_private` for this user, from the user database. What cannot be read is not private.
    pub(super) fn private_group(gid: u32) -> bool {
        // SAFETY: geteuid cannot fail and has no side effects.
        let Some(me) = user(unsafe { libc::geteuid() }) else { return false };
        let Some(group) = group(gid) else { return false };
        is_private(gid, &me, &group, &every_account())
    }

    fn user(uid: u32) -> Option<Account> {
        let mut buffer = vec![0u8; 16 * 1024];
        // SAFETY: the record's strings live in `buffer`, which outlives their reads here.
        unsafe {
            let mut record: libc::passwd = std::mem::zeroed();
            let mut found = std::ptr::null_mut();
            if libc::getpwuid_r(uid, &mut record, buffer.as_mut_ptr().cast(), buffer.len(), &mut found) != 0 || found.is_null() {
                return None;
            }
            Some(Account { name: CStr::from_ptr(record.pw_name).to_bytes().to_vec(), uid: record.pw_uid, gid: record.pw_gid })
        }
    }

    fn group(gid: u32) -> Option<Group> {
        let mut buffer = vec![0u8; 64 * 1024];
        // SAFETY: as in `user`; the member list ends with a null pointer.
        unsafe {
            let mut record: libc::group = std::mem::zeroed();
            let mut found = std::ptr::null_mut();
            if libc::getgrgid_r(gid, &mut record, buffer.as_mut_ptr().cast(), buffer.len(), &mut found) != 0 || found.is_null() {
                return None;
            }
            let mut members = Vec::new();
            let mut member = record.gr_mem;
            while !member.is_null() && !(*member).is_null() {
                members.push(CStr::from_ptr(*member).to_bytes().to_vec());
                member = member.add(1);
            }
            Some(Group { name: CStr::from_ptr(record.gr_name).to_bytes().to_vec(), members })
        }
    }

    /// Every account, with `getpwent`, which keeps one cursor for the whole process.
    fn every_account() -> Vec<Account> {
        static CURSOR: Mutex<()> = Mutex::new(());
        let _held = CURSOR.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut accounts = Vec::new();
        // SAFETY: each record is copied out before the next call reuses it, under the lock.
        unsafe {
            libc::setpwent();
            loop {
                let record = libc::getpwent();
                if record.is_null() {
                    break;
                }
                accounts.push(Account { name: CStr::from_ptr((*record).pw_name).to_bytes().to_vec(), uid: (*record).pw_uid, gid: (*record).pw_gid });
            }
            libc::endpwent();
        }
        accounts
    }
}

/// Who may change `path`, from its owner and access list.
#[cfg(windows)]
fn guard(path: &Path) -> Option<Guard> {
    use std::os::windows::ffi::OsStrExt as _;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{GetAce, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID};
    // As winnt.h defines them.
    const ALLOWED: u8 = 0;
    const DENIED: u8 = 1;
    const INHERIT_ONLY: u8 = 0x08;
    const WRITE_DATA: u32 = 0x2;
    const APPEND_DATA: u32 = 0x4;
    const DELETE_CHILD: u32 = 0x40;
    const DELETE: u32 = 0x1_0000;
    const WRITE_DAC: u32 = 0x4_0000;
    const WRITE_OWNER: u32 = 0x8_0000;
    const GENERIC_ALL: u32 = 0x1000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    let folder = std::fs::metadata(path).ok()?.is_dir();
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut owner, mut dacl, mut descriptor): (PSID, *mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut(), null_mut());
    // SAFETY: the name ends in a NUL; owner and dacl point into the descriptor, freed once they are read.
    let status = unsafe { GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut owner, null_mut(), &mut dacl, null_mut(), &mut descriptor) };
    if status != ERROR_SUCCESS {
        return None;
    }
    let everything = Others { change: true, add: true, remove: true };
    let read = || -> Option<Guard> {
        let trusted_owner = trusted_sid(owner);
        // No access list lets everyone do everything.
        if dacl.is_null() {
            return Some(Guard { trusted_owner, others: everything });
        }
        let mut others = Others::default();
        // SAFETY: the access list is the descriptor's, still alive.
        for index in 0..u32::from(unsafe { (*dacl).AceCount }) {
            let mut ace = null_mut();
            // SAFETY: as above; GetAce points `ace` inside it.
            if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                return None;
            }
            // SAFETY: every entry starts with its header.
            let header = unsafe { &*ace.cast::<ACE_HEADER>() };
            if header.AceFlags & INHERIT_ONLY != 0 || header.AceType == DENIED {
                continue;
            }
            if header.AceType != ALLOWED {
                // Kinds that may grant access in ways not read here: as if they granted everything.
                others = everything;
                continue;
            }
            // SAFETY: an allowed entry is an ACCESS_ALLOWED_ACE, its SID starting at SidStart.
            let allowed = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
            if trusted_sid(std::ptr::addr_of!(allowed.SidStart).cast_mut().cast()) {
                continue;
            }
            let mask = allowed.Mask;
            let writes = mask & (WRITE_DATA | APPEND_DATA | GENERIC_WRITE | GENERIC_ALL) != 0;
            others.change |= mask & (DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_ALL) != 0 || (writes && !folder);
            others.add |= writes && folder;
            others.remove |= folder && mask & (DELETE_CHILD | GENERIC_ALL) != 0;
        }
        Some(Guard { trusted_owner, others })
    };
    let guard = read();
    // SAFETY: the descriptor GetNamedSecurityInfoW allocated, freed once.
    unsafe { LocalFree(descriptor) };
    guard
}

/// Whether `sid` is the system, administrators, TrustedInstaller or this user.
#[cfg(windows)]
fn trusted_sid(sid: windows_sys::Win32::Security::PSID) -> bool {
    const SYSTEM: &str = "S-1-5-18";
    const ADMINISTRATORS: &str = "S-1-5-32-544";
    const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
    sid_text(sid).is_some_and(|sid| matches!(sid.as_str(), SYSTEM | ADMINISTRATORS | TRUSTED_INSTALLER) || this_user().is_some_and(|me| *me == sid))
}

#[cfg(windows)]
fn sid_text(sid: windows_sys::Win32::Security::PSID) -> Option<String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    if sid.is_null() {
        return None;
    }
    let mut text = std::ptr::null_mut();
    // SAFETY: `sid` points at a SID inside a live descriptor or token record.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return None;
    }
    // SAFETY: the system wrote a NUL-terminated string at `text`, freed once after it is copied.
    unsafe {
        let length = (0..).take_while(|&index| *text.add(index) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Some(sid)
    }
}

/// This process's user, as a SID string.
#[cfg(windows)]
fn this_user() -> Option<&'static String> {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    static USER: OnceLock<Option<String>> = OnceLock::new();
    USER.get_or_init(|| {
        let mut token = std::ptr::null_mut();
        // SAFETY: the process's own pseudo handle; the token is closed below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let mut size = 0u32;
        // SAFETY: asks only for the size the record needs.
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size) };
        // Aligned for the pointer at the record's start.
        let mut record = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: `record` holds `size` bytes; the SID it points to lives inside it.
        unsafe {
            let got = GetTokenInformation(token, TokenUser, record.as_mut_ptr().cast(), size, &mut size);
            CloseHandle(token);
            (got != 0).then(|| sid_text((*record.as_ptr().cast::<TOKEN_USER>()).User.Sid)).flatten()
        }
    })
    .as_ref()
}

#[cfg(not(any(unix, windows)))]
fn guard(_: &Path) -> Option<Guard> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const SAFE: Guard = Guard { trusted_owner: true, others: Others { change: false, add: false, remove: false } };

    /// `program` and every folder up to the root safe, but for `exceptions`.
    fn first_unsafe(program: &str, exceptions: &[(&str, Guard)]) -> Option<PathBuf> {
        let guard = |path: &Path| Some(exceptions.iter().find(|(at, _)| Path::new(at) == path).map_or(SAFE, |(_, guard)| *guard));
        unsafe_step(Path::new(program), &guard).map(Path::to_path_buf)
    }

    #[test]
    fn only_a_program_nobody_else_can_change_is_safe() {
        let others = |others: Others| Guard { trusted_owner: true, others };
        let adds = Others { add: true, ..Others::default() };
        assert_eq!(first_unsafe("/a/b/rclone", &[]), None);
        // Owned by someone else: the program, its folder or one above.
        let theirs = Guard { trusted_owner: false, ..SAFE };
        for at in ["/a/b/rclone", "/a/b", "/a", "/"] {
            assert_eq!(first_unsafe("/a/b/rclone", &[(at, theirs)]), Some(PathBuf::from(at)), "{at}");
        }
        // Others may change the program.
        assert_eq!(first_unsafe("/a/b/rclone", &[("/a/b/rclone", others(Others { change: true, ..Others::default() }))]), Some("/a/b/rclone".into()));
        // Others may add beside it, as in a folder Users can write to: refused.
        assert_eq!(first_unsafe("/a/b/rclone", &[("/a/b", others(adds))]), Some("/a/b".into()));
        // Further up, adding is allowed, as C:\ProgramData lets everyone create folders...
        assert_eq!(first_unsafe("/a/b/rclone", &[("/a", others(adds))]), None);
        // ...but not taking away what is there, which would let them put their own in its place.
        assert_eq!(first_unsafe("/a/b/rclone", &[("/a", others(Others { remove: true, ..Others::default() }))]), Some("/a".into()));
        assert_eq!(first_unsafe("/a/b/rclone", &[("/", others(Others { change: true, ..Others::default() }))]), Some("/".into()));
        // What cannot be read is not safe.
        assert_eq!(unsafe_step(Path::new("/a/b/rclone"), &|path: &Path| (path != Path::new("/a")).then_some(SAFE)), Some(Path::new("/a")));
        assert_eq!(unsafe_step(Path::new("/a/b/rclone"), &|path: &Path| (path != Path::new("/a/b/rclone")).then_some(SAFE)), Some(Path::new("/a/b/rclone")));
    }

    #[cfg(unix)]
    #[test]
    fn group_write_counts_unless_the_group_is_this_users_private_one() {
        use accounts::{is_private, Account, Group};
        let account = |name: &str, uid: u32, gid: u32| Account { name: name.into(), uid, gid };
        let group = |name: &str, members: &[&str]| Group { name: name.into(), members: members.iter().map(|member| member.as_bytes().to_vec()).collect() };
        let (ann, bob) = (account("ann", 1000, 1000), account("bob", 1001, 1001));
        let everyone = [ann.clone(), bob.clone()];
        // ~/.local/bin made 0775 under umask 002, with user private groups.
        assert!(is_private(1000, &ann, &group("ann", &[]), &everyone));
        assert!(is_private(1000, &ann, &group("ann", &["ann"]), &everyone), "listed as its own member");
        assert!(!is_private(1000, &ann, &group("ann", &["ann", "bob"]), &everyone), "another member");
        assert!(!is_private(1000, &ann, &group("ann", &[]), &[ann.clone(), bob, account("carol", 1002, 1000)]), "another account's primary group");
        assert!(!is_private(50, &ann, &group("staff", &[]), &everyone), "a shared group, as Debian's staff");
        assert!(!is_private(1000, &ann, &group("users", &[]), &everyone), "not named after its user");
        assert!(!is_private(1001, &ann, &group("bob", &[]), &everyone), "someone else's private group");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_in_a_folder_everyone_may_write_to_is_refused() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = crate::api::drive::files_test::Scratch::new();
        let program = dir.0.join("rclone");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        let real = std::fs::canonicalize(&program).unwrap();
        assert_eq!(trusted(&program), Ok(real.clone()), "a folder of one's own, in the sticky /tmp");
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(trusted(&program).is_err_and(|why| why.contains(&real.parent().unwrap().display().to_string())), "{:?}", trusted(&program));
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o757)).unwrap();
        assert!(trusted(&program).is_err(), "a program everyone may write");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

        // Through a link to its folder, even one in a folder others may change, the real path
        // is checked and is what starts, so swapping the link afterwards starts nothing else.
        let links = dir.0.join("links");
        std::fs::create_dir(&links).unwrap();
        std::fs::set_permissions(&links, std::fs::Permissions::from_mode(0o777)).unwrap();
        std::os::unix::fs::symlink(&dir.0, links.join("bin")).unwrap();
        assert_eq!(trusted(&links.join("bin/rclone")), Ok(real.clone()));
        // A link may lead only to a program of its own name.
        let other = dir.0.join("python3");
        std::fs::copy(&program, &other).unwrap();
        std::os::unix::fs::symlink(&other, links.join("rclone")).unwrap();
        assert!(trusted(&links.join("rclone")).is_err_and(|why| why.contains("python3")), "{:?}", trusted(&links.join("rclone")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn posix_acl_checks_other_writers_but_allows_read_only_entries() {
        let blob = |entries: &[(u16, u16, u32)]| -> Vec<u8> {
            let mut out = 2u32.to_ne_bytes().to_vec();
            for &(tag, perm, id) in entries {
                out.extend_from_slice(&tag.to_ne_bytes());
                out.extend_from_slice(&perm.to_ne_bytes());
                out.extend_from_slice(&id.to_ne_bytes());
            }
            out
        };
        let private = |gid: u32| gid == 1000;
        // Read-only named user + writable private group -> safe.
        let ro_user = blob(&[(0x01, 7, u32::MAX), (0x02, 5, 1001), (0x04, 7, u32::MAX), (0x10, 7, u32::MAX), (0x20, 5, u32::MAX)]);
        assert!(!parse_posix_acl_other_write(&ro_user, 1000, 1000, private));
        // Writable named other user under private group -> rejected.
        let rw_user = blob(&[(0x01, 7, u32::MAX), (0x02, 7, 1001), (0x04, 7, u32::MAX), (0x10, 7, u32::MAX), (0x20, 5, u32::MAX)]);
        assert!(parse_posix_acl_other_write(&rw_user, 1000, 1000, private));
        // Same entry masked to read-only by ACL_MASK -> safe.
        let masked = blob(&[(0x01, 7, u32::MAX), (0x02, 7, 1001), (0x04, 7, u32::MAX), (0x10, 5, u32::MAX), (0x20, 5, u32::MAX)]);
        assert!(!parse_posix_acl_other_write(&masked, 1000, 1000, private));
        // Malformed blob fails closed.
        assert!(parse_posix_acl_other_write(&[1, 2, 3], 1000, 1000, private));
    }

    /// A folder anyone may write to, as another user could make under
    /// C:\ProgramData, with an rclone.exe in it.
    #[cfg(windows)]
    #[test]
    fn a_program_in_a_folder_everyone_may_write_to_is_refused() {
        let dir = crate::api::drive::files_test::Scratch::new();
        let program = dir.0.join("rclone.exe");
        std::fs::write(&program, b"MZ").unwrap();
        assert!(trusted(&program).is_ok_and(|real| real.ends_with("rclone.exe") && !real.to_string_lossy().starts_with(r"\\")), "a folder of one's own: {:?}", trusted(&program));
        // Everyone (S-1-1-0) may modify the folder and what is made in it.
        let granted = std::process::Command::new("icacls").arg(&dir.0).args(["/grant", "*S-1-1-0:(OI)(CI)M"]).output().unwrap();
        assert!(granted.status.success(), "{}", String::from_utf8_lossy(&granted.stdout));
        assert!(trusted(&program).is_err(), "refused once everyone may write to it");
    }
}
