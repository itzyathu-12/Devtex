use keyring::{Entry, Error as KeyringError};
use zeroize::Zeroizing;

const SERVICE_NAME: &str = "com.devtex.desktop";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialState {
    Missing,
    Stored,
    Unreadable,
}

fn valid_provider(provider: &str) -> bool {
    ["gemini", "groq", "openai", "github"].contains(&provider)
}

fn entry(provider: &str) -> Result<Entry, String> {
    if !valid_provider(provider) {
        return Err("Unsupported credential provider.".into());
    }
    Entry::new(SERVICE_NAME, provider)
        .map_err(|_| "The operating-system secure credential store is unavailable.".to_owned())
}

fn valid_secret(value: &str) -> bool {
    (20..=4096).contains(&value.len())
        && !value.chars().any(|character| character.is_whitespace() || character == '\0')
}

pub fn state(provider: &str) -> Result<CredentialState, String> {
    let entry = entry(provider)?;
    match entry.get_password() {
        Ok(value) => {
            let value = Zeroizing::new(value);
            if valid_secret(&value) {
                Ok(CredentialState::Stored)
            } else {
                Ok(CredentialState::Unreadable)
            }
        },
        Err(KeyringError::NoEntry) => Ok(CredentialState::Missing),
        Err(_) => Ok(CredentialState::Unreadable),
    }
}

/// Read a credential only inside the Rust service layer. Never expose it to the renderer.
pub fn read_secret(provider: &str) -> Result<Zeroizing<String>, String> {
    let entry = entry(provider)?;
    match entry.get_password() {
        Ok(value) => {
            let value = Zeroizing::new(value);
            if valid_secret(&value) {
                Ok(value)
            } else {
                Err("The saved credential is unreadable or has an invalid format.".into())
            }
        },
        Err(KeyringError::NoEntry) => Err("No credential is saved for this provider.".into()),
        Err(_) => Err("The operating-system secure credential store could not read this credential.".into()),
    }
}

pub fn save_secret(provider: &str, value: String) -> Result<(), String> {
    let value = Zeroizing::new(value);
    if !valid_secret(&value) {
        return Err("Credential format is invalid. Check its length and remove whitespace.".into());
    }

    let entry = entry(provider)?;
    match entry.get_password() {
        Ok(existing) => {
            let existing = Zeroizing::new(existing);
            if !valid_secret(&existing) {
                return Err("The existing credential is unreadable. Remove it before saving a replacement.".into());
            }
        }
        Ok(_) => {
            return Err("The existing credential is unreadable. Remove it before saving a replacement.".into());
        }
        Err(KeyringError::NoEntry) => {}
        Err(_) => {
            return Err("The existing credential could not be verified. It was not changed.".into());
        }
    }

    entry.set_password(&value)
        .map_err(|_| "The credential could not be saved in the operating-system secure store.".to_owned())
}

pub fn remove_secret(provider: &str) -> Result<(), String> {
    let entry = entry(provider)?;
    match entry.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(_) => Err("The credential could not be removed from the operating-system secure store.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_providers_are_allowed() {
        assert!(valid_provider("gemini"));
        assert!(valid_provider("groq"));
        assert!(valid_provider("openai"));
        assert!(valid_provider("github"));
        assert!(!valid_provider("unknown-provider"));
    }

    #[test]
    fn secrets_require_a_bounded_non_whitespace_value() {
        assert!(!valid_secret(""));
        assert!(!valid_secret("short"));
        assert!(!valid_secret("a secret value that has spaces"));
        assert!(!valid_secret(&"x".repeat(4097)));
        assert!(valid_secret(&"x".repeat(32)));
    }
}
