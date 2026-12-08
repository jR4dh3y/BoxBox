//! Server credentials in the user's keyring, through oo7. On the host that is
//! the freedesktop Secret Service (GNOME Keyring, KWallet, KeePassXC); inside
//! Flatpak it is an encrypted keyring file that the Secret portal unlocks, so
//! the sandbox needs no access to the host's keyring. Items keep the attributes
//! earlier versions wrote, so logins saved before still load. Every call
//! blocks, and may wait for the user to unlock the keyring, so it runs off the
//! UI thread.

use std::collections::HashMap;

use anyhow::{Context as _, Result};

/// The schema attribute libsecret writes, so keyring browsers group the items.
const SCHEMA: &str = "app.boxbox.Server";

fn attributes(server: &str) -> HashMap<&'static str, &str> {
    HashMap::from([("xdg:schema", SCHEMA), ("server", server)])
}

/// The keyring, unlocked; unlocking may ask the user.
async fn keyring() -> Result<oo7::Keyring> {
    let keyring = oo7::Keyring::new().await.context("no keyring service is running")?;
    keyring.unlock().await.context("the keyring stayed locked")?;
    Ok(keyring)
}

/// Saves the credential for a server connection, replacing any earlier one.
pub fn store(server: &str, label: &str, credential: &str) -> Result<()> {
    async_io::block_on(async {
        keyring().await?.create_item(label, &attributes(server), credential, true).await.context("the keyring did not save the credential")
    })
}

/// The saved credential for a server connection, if there is one.
pub fn lookup(server: &str) -> Result<Option<String>> {
    async_io::block_on(async {
        let keyring = keyring().await?;
        let Some(item) = keyring.search_items(&attributes(server)).await?.into_iter().next() else { return Ok(None) };
        if item.is_locked().await? {
            item.unlock().await.context("the keyring stayed locked")?;
        }
        let secret = item.secret().await.context("the keyring did not hand over the credential")?;
        Ok(Some(String::from_utf8(secret.to_vec()).context("the saved credential is not text")?))
    })
}

/// Forgets a server connection's credential.
pub fn delete(server: &str) -> Result<()> {
    async_io::block_on(async { keyring().await?.delete(&attributes(server)).await.context("the keyring did not forget the credential") })
}
