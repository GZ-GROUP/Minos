//! Passwords live only in the operating-system keychain. Linux without a
//! Secret Service falls back to asking for the password on every connection.

use zeroize::Zeroizing;

use super::error::{RemoteError, RemoteResult};

const SERVICE: &str = "minos-remote-servers";

fn entry(label: &str) -> Result<keyring::Entry, RemoteError> {
    keyring::Entry::new(SERVICE, label).map_err(|error| RemoteError::Keychain(error.to_string()))
}

pub fn store(label: &str, password: &str) -> RemoteResult<()> {
    let secret = Zeroizing::new(password.to_string());
    entry(label)?
        .set_password(secret.as_str())
        .map_err(|error| RemoteError::Keychain(error.to_string()))
}

pub fn load(label: &str) -> RemoteResult<Option<String>> {
    match entry(label)?.get_password() {
        Ok(password) => Ok(Some(password)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(RemoteError::Keychain(error.to_string())),
    }
}

pub fn remove(label: &str) -> RemoteResult<()> {
    match entry(label)?.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(RemoteError::Keychain(error.to_string())),
    }
}
