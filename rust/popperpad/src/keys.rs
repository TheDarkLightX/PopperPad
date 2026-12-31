//! Ed25519 signing keys kept in files.

use crate::files;
use ed25519_dalek::Signer;
use popperpad_core::key_file::{read_private_key, write_private_key, KeyProblem};
use popperpad_core::verifier::ed25519_verifier_ref;
use popperpad_core::{Error, Result};
use std::fmt::{Debug, Formatter};
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// A private key. The account it controls is named by a hash of its public half.
pub struct SigningKey {
    private: ed25519_dalek::SigningKey,
    public_key: [u8; 32],
    reference: String,
}

impl SigningKey {
    #[must_use]
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        let private = ed25519_dalek::SigningKey::from_bytes(seed);
        let public_key = private.verifying_key().to_bytes();
        Self {
            private,
            public_key,
            reference: ed25519_verifier_ref(&public_key).expect("a key of 32 bytes"),
        }
    }

    /// Write a new key that only its owner can read. An existing file is never replaced.
    pub fn create(path: &Path) -> Result<Self> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|error| Error::new("OSError", error.to_string()))?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|error| files::os_error(&error, path))?;
        file.write_all(write_private_key(&seed).as_bytes())
            .map_err(|error| files::os_error_without_path(&error))?;
        Ok(Self::from_seed(&seed))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let file = files::read(path)?;
        let seed = read_private_key(&file).map_err(|problem| {
            let problem = match problem {
                KeyProblem::NotPrivatePem => "is not an unencrypted PEM private key",
                KeyProblem::NotEd25519 => "does not hold an Ed25519 key",
            };
            Error::validation(format!("{} {problem}", path.display()))
        })?;
        Ok(Self::from_seed(&seed))
    }

    #[must_use]
    pub const fn public_key(&self) -> &[u8; 32] {
        &self.public_key
    }

    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.private.sign(message).to_bytes()
    }
}

/// Shows the account, not the key.
impl Debug for SigningKey {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "SigningKey({})", self.reference)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_new_key_is_its_owners_alone_and_is_never_replaced() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("key.pem");
        let key = SigningKey::create(&path).expect("a new key");
        let mode = fs::metadata(&path).expect("the file").permissions().mode();
        assert_eq!(mode & 0o077, 0, "nobody else can read it");
        let text = fs::read_to_string(&path).expect("the file");
        let again = SigningKey::load(&path).expect("the same key");
        assert_eq!(again.reference(), key.reference());

        let error = SigningKey::create(&path).expect_err("a file is there");
        assert_eq!(error.class, "FileExistsError");
        assert_eq!(fs::read_to_string(&path).expect("the file"), text);
        let other = SigningKey::create(&folder.path().join("other.pem")).expect("another key");
        assert_ne!(other.reference(), key.reference());
    }

    #[test]
    fn neither_an_error_nor_a_debug_text_shows_the_private_key() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("key.pem");
        let key = SigningKey::from_seed(&[7; 32]);
        assert_eq!(
            format!("{key:?}"),
            format!("SigningKey({})", key.reference())
        );
        let text = write_private_key(&[7; 32]);
        let secret = &text[text.len() - 60..text.len() - 30];
        fs::write(&path, text.replacen("MC4C", "MC*C", 1)).expect("a damaged file");
        let error = SigningKey::load(&path).expect_err("a damaged key");
        assert!(!format!("{error:?}").contains(secret));
    }
}
