//! Connection secrets in the current user's Windows Credential Manager.

use std::io;
use std::ptr::null_mut;

use anyhow::{Context as _, Result};
use windows_sys::Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*};

/// Whose secret an item holds. Each kind has its own target prefix, so one
/// kind of connection never reads another's credential.
#[derive(Clone, Copy, Debug)]
pub enum Owner<'a> {
    /// A paired BoxBox server, by its saved connection's id.
    Server(&'a str),
    /// A Google Drive connection, by its id.
    GoogleDrive(&'a str),
    /// An S3-compatible bucket's secret access key, by its connection's id.
    Bucket(&'a str),
}

/// Server items keep the target earlier versions wrote.
fn target_name(owner: Owner<'_>) -> String {
    match owner {
        Owner::Server(id) => format!("BoxBox/Server/{id}"),
        Owner::GoogleDrive(id) => format!("BoxBox/GoogleDrive/{id}"),
        Owner::Bucket(id) => format!("BoxBox/S3Bucket/{id}"),
    }
}

fn target(owner: Owner<'_>) -> Vec<u16> {
    crate::windows::wide(target_name(owner))
}

pub fn store(owner: Owner<'_>, label: &str, credential: &str) -> Result<()> {
    let mut target = target(owner);
    let mut label = crate::windows::wide(label);
    let mut bytes = credential.as_bytes().to_vec();
    let record = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        Comment: label.as_mut_ptr(),
        CredentialBlobSize: u32::try_from(bytes.len())?,
        CredentialBlob: bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    crate::windows::ensure_win32(unsafe { CredWriteW(&record, 0) })
        .context("Windows Credential Manager could not save the credential")
}

pub fn lookup(owner: Owner<'_>) -> Result<Option<String>> {
    let target = target(owner);
    let mut record = null_mut();
    if let Err(error) = crate::windows::ensure_win32(unsafe {
        CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut record)
    }) {
        return if error.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
            Ok(None)
        } else {
            Err(error.into())
        };
    }
    let value = unsafe {
        let size = (*record).CredentialBlobSize as usize;
        let bytes = if size == 0 {
            &[]
        } else {
            std::slice::from_raw_parts((*record).CredentialBlob, size)
        };
        let value = String::from_utf8(bytes.to_vec());
        CredFree(record.cast());
        value
    };
    Ok(Some(value.context("the saved credential is not UTF-8")?))
}

pub fn delete(owner: Owner<'_>) -> Result<()> {
    let target = target(owner);
    match crate::windows::ensure_win32(unsafe {
        CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0)
    }) {
        Err(error) if error.raw_os_error() != Some(ERROR_NOT_FOUND as i32) => {
            Err(io::Error::from(error).into())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_keep_their_target_and_google_has_its_own() {
        assert_eq!(target_name(Owner::Server("a1")), "BoxBox/Server/a1");
        assert_eq!(target_name(Owner::GoogleDrive("a1")), "BoxBox/GoogleDrive/a1");
        assert_eq!(target_name(Owner::Bucket("a1")), "BoxBox/S3Bucket/a1");
    }
}
