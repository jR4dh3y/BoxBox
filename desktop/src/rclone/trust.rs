//! Whether a program found on this computer is safe to start. BoxBox runs
//! rclone as whoever opens the Google Drive screen, so a program another
//! user could put in place, or swap, would run as that person. It is safe
//! when nobody but the system, administrators and this user can change it,
//! add anything beside it (such as a library it would load), or take away
//! a folder on the way to it.

use std::path::Path;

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

/// Why the program at `found` must not be started, or `None` when it is
/// safe. Its real path is checked, and for a link also the folder the link
/// is in, so nobody else can point it elsewhere.
pub(super) fn refusal(found: &Path) -> Option<String> {
    let changeable = |path: &Path| format!("{} can be changed by other users", path.display());
    let Ok(real) = std::fs::canonicalize(found) else { return Some("it cannot be found".into()) };
    if let Some(path) = unsafe_step(&real, &guard) {
        return Some(changeable(path));
    }
    let Some(Ok(folder)) = found.parent().map(std::fs::canonicalize) else { return Some("its folder cannot be found".into()) };
    if real.parent() == Some(folder.as_path()) {
        return None;
    }
    unsafe_folder(&folder, &guard).map(changeable)
}

/// Who may change `path`, from its owner and mode. Group write counts only
/// for a group other than root's and the owner's own private one.
#[cfg(unix)]
fn guard(path: &Path) -> Option<Guard> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = std::fs::metadata(path).ok()?;
    // SAFETY: geteuid cannot fail and has no side effects.
    let me = unsafe { libc::geteuid() };
    let mode = metadata.mode();
    let writes = mode & 0o002 != 0 || (mode & 0o020 != 0 && !own_group(metadata.gid(), metadata.uid()));
    let folder = metadata.is_dir();
    // In a sticky folder, such as /tmp, only an entry's owner may remove it.
    let sticky = mode & 0o1000 != 0;
    let others = Others { change: writes && !folder, add: writes && folder, remove: writes && folder && !sticky };
    Some(Guard { trusted_owner: metadata.uid() == 0 || metadata.uid() == me, others })
}

/// Whether `gid` is root's group, or `owner`'s own private group: its
/// primary group, with no other members, as user private groups are.
#[cfg(unix)]
fn own_group(gid: u32, owner: u32) -> bool {
    use std::ffi::CStr;
    if gid == 0 {
        return true;
    }
    let mut buffer = vec![0u8; 16 * 1024];
    // SAFETY: both records and their strings live in `buffer`, which outlives every read of them below.
    unsafe {
        let mut user: libc::passwd = std::mem::zeroed();
        let mut found = std::ptr::null_mut();
        if libc::getpwuid_r(owner, &mut user, buffer.as_mut_ptr().cast(), buffer.len(), &mut found) != 0 || found.is_null() || user.pw_gid != gid {
            return false;
        }
        let name = CStr::from_ptr(user.pw_name).to_owned();
        let mut group: libc::group = std::mem::zeroed();
        let mut found = std::ptr::null_mut();
        if libc::getgrgid_r(gid, &mut group, buffer.as_mut_ptr().cast(), buffer.len(), &mut found) != 0 || found.is_null() {
            return false;
        }
        let mut member = group.gr_mem;
        while !member.is_null() && !(*member).is_null() {
            if CStr::from_ptr(*member) != name.as_c_str() {
                return false;
            }
            member = member.add(1);
        }
        true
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

    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_in_a_folder_everyone_may_write_to_is_refused() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = crate::api::drive::files_test::Scratch::new();
        let program = dir.0.join("rclone");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(refusal(&program), None, "a folder of one's own, in the sticky /tmp");
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(refusal(&program).is_some_and(|why| why.contains(&dir.0.display().to_string())), "{:?}", refusal(&program));
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o757)).unwrap();
        assert!(refusal(&program).is_some(), "a program everyone may write");
        // A link is safe only in a folder nobody else can change.
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let links = dir.0.join("links");
        std::fs::create_dir(&links).unwrap();
        std::os::unix::fs::symlink(&program, links.join("rclone")).unwrap();
        std::fs::set_permissions(&links, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(refusal(&links.join("rclone")), None);
        std::fs::set_permissions(&links, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(refusal(&links.join("rclone")).is_some());
    }

    /// A folder anyone may write to, as another user could make under
    /// C:\ProgramData, with an rclone.exe in it.
    #[cfg(windows)]
    #[test]
    fn a_program_in_a_folder_everyone_may_write_to_is_refused() {
        let dir = crate::api::drive::files_test::Scratch::new();
        let program = dir.0.join("rclone.exe");
        std::fs::write(&program, b"MZ").unwrap();
        assert_eq!(refusal(&program), None, "a folder of one's own");
        // Everyone (S-1-1-0) may modify the folder and what is made in it.
        let granted = std::process::Command::new("icacls").arg(&dir.0).args(["/grant", "*S-1-1-0:(OI)(CI)M"]).output().unwrap();
        assert!(granted.status.success(), "{}", String::from_utf8_lossy(&granted.stdout));
        assert!(refusal(&program).is_some(), "refused once everyone may write to it");
    }
}
