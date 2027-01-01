//! Connection secrets in the user's keyring, through oo7. On the host that is
//! the freedesktop Secret Service (GNOME Keyring, KWallet, KeePassXC); inside
//! Flatpak it is an encrypted keyring file that the Secret portal unlocks, so
//! the sandbox needs no access to the host's keyring. Server items keep the
//! attributes earlier versions wrote, so logins saved before still load. Every
//! call blocks, and may wait for the user to unlock the keyring, so it runs
//! off the UI thread.

use std::collections::HashMap;

use anyhow::{Context as _, Result};

/// Whose secret an item holds. Each kind has its own schema, so one kind of
/// connection never reads another's credential.
#[derive(Clone, Copy, Debug)]
pub enum Owner<'a> {
    /// A paired BoxBox server, by its saved connection's id.
    Server(&'a str),
    /// A Google Drive connection, by its id.
    GoogleDrive(&'a str),
    /// An S3-compatible bucket's secret access key, by its connection's id.
    Bucket(&'a str),
}

/// The attributes libsecret writes, so keyring browsers group the items.
fn attributes(owner: Owner<'_>) -> HashMap<&'static str, &str> {
    match owner {
        Owner::Server(id) => HashMap::from([("xdg:schema", "app.boxbox.Server"), ("server", id)]),
        Owner::GoogleDrive(id) => HashMap::from([("xdg:schema", "app.boxbox.GoogleDrive"), ("connection", id)]),
        Owner::Bucket(id) => HashMap::from([("xdg:schema", "app.boxbox.S3Bucket"), ("connection", id)]),
    }
}

/// The keyring, unlocked; unlocking may ask the user.
async fn keyring() -> Result<oo7::Keyring> {
    let keyring = oo7::Keyring::new().await.context("no keyring service is running")?;
    keyring.unlock().await.context("the keyring stayed locked")?;
    Ok(keyring)
}

/// Saves a connection's secret, replacing any earlier one.
pub fn store(owner: Owner<'_>, label: &str, secret: &str) -> Result<()> {
    async_io::block_on(async {
        keyring().await?.create_item(label, &attributes(owner), secret, true).await.context("the keyring did not save the credential")
    })
}

/// A connection's saved secret, if there is one.
pub fn lookup(owner: Owner<'_>) -> Result<Option<String>> {
    async_io::block_on(async {
        let keyring = keyring().await?;
        let Some(item) = keyring.search_items(&attributes(owner)).await?.into_iter().next() else { return Ok(None) };
        if item.is_locked().await? {
            item.unlock().await.context("the keyring stayed locked")?;
        }
        let secret = item.secret().await.context("the keyring did not hand over the credential")?;
        Ok(Some(String::from_utf8(secret.to_vec()).context("the saved credential is not text")?))
    })
}

/// Forgets a connection's secret.
pub fn delete(owner: Owner<'_>) -> Result<()> {
    async_io::block_on(async { keyring().await?.delete(&attributes(owner)).await.context("the keyring did not forget the credential") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_keep_their_schema_and_google_has_its_own() {
        assert_eq!(attributes(Owner::Server("a1")), HashMap::from([("xdg:schema", "app.boxbox.Server"), ("server", "a1")]));
        let google = attributes(Owner::GoogleDrive("a1"));
        assert_eq!(google.get("xdg:schema"), Some(&"app.boxbox.GoogleDrive"));
        assert!(!google.contains_key("server"), "a server lookup by the same id cannot find it");
        let bucket = attributes(Owner::Bucket("a1"));
        assert_eq!(bucket.get("xdg:schema"), Some(&"app.boxbox.S3Bucket"));
        assert_ne!(bucket, google, "a bucket's key is not a Google sign-in");
    }
}
