//! Stream keys in the system keyring (Secret Service via zbus: gnome-keyring,
//! KWallet or KeePassXC). Keys are never written to the config files.

use anyhow::{anyhow, Result};
use uuid::Uuid;

const SERVICE: &str = "weavr-stream-keys";

fn entry(dest: Uuid) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &dest.to_string()).map_err(|e| anyhow!("keyring unavailable: {e}"))
}

pub fn set_stream_key(dest: Uuid, key: &str) -> Result<()> {
    let e = entry(dest)?;
    if key.is_empty() {
        return delete_stream_key(dest);
    }
    e.set_password(key).map_err(|e| anyhow!("could not save stream key: {e}"))
}

/// Ok(None) when no key is stored.
pub fn get_stream_key(dest: Uuid) -> Result<Option<String>> {
    match entry(dest)?.get_password() {
        Ok(k) => Ok(Some(k)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(anyhow!("could not read stream key: {e}")),
    }
}

pub fn delete_stream_key(dest: Uuid) -> Result<()> {
    match entry(dest)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(anyhow!("could not delete stream key: {e}")),
    }
}

/// Mask a key for display: "live_****wxyz".
pub fn mask(key: &str) -> String {
    let n = key.chars().count();
    if n <= 4 {
        return "*".repeat(n);
    }
    let tail: String = key.chars().skip(n - 4).collect();
    format!("{}{}", "*".repeat((n - 4).min(12)), tail)
}

#[cfg(test)]
mod tests {
    #[test]
    fn masking() {
        assert_eq!(super::mask("abc"), "***");
        assert_eq!(super::mask("live_123456789"), "**********6789");
    }
}
