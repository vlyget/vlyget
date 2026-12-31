//! Private keys, in files that only open with a passphrase.
//!
//! The key itself is an ordinary encrypted PKCS#8 one ("BEGIN ENCRYPTED PRIVATE KEY"), protected with
//! scrypt and AES. OpenSSL can read it too, so it doesn't depend on this program.

use ed25519_dalek::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use ed25519_dalek::{Signer, SigningKey};
use pkcs8::LineEnding;
use serde::{Deserialize, Serialize};
use std::io::{IsTerminal, Write};
use std::path::Path;
use vlyget_core::envelope::{hex, unhex};
use vlyget_core::trust::{Purpose, TrustedKey};
use vlyget_core::{Error, Kind, Result};

/// For a build on GitHub, where nobody can type. Only for package keys: the catalog decides what everyone gets, so
/// signing that always needs a person.
const PASSPHRASE_VARIABLE: &str = "VLYGET_PASSPHRASE";

const SHORTEST_PASSPHRASE: usize = 12;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct KeyFile {
    /// So that whoever finds it knows what it is.
    about: String,
    purpose: String,
    owner: String,
    public: String,
    private: String,
}

pub struct Key {
    pub public: TrustedKey,
    private: SigningKey,
}

impl Key {
    /// For the wrong purpose there's an error, although VlyGet wouldn't accept the signature anyway.
    pub fn open(path: &Path, purpose: Purpose) -> Result<Self> {
        let bad = |what: &str| {
            Error::failed(
                format!("{} {what}.", path.display()),
                "Check that it's the right file, or use your backup of it.",
            )
        };
        let text = std::fs::read_to_string(path).map_err(|error| {
            Error::new(
                Kind::NotFound,
                format!("Could not read the key {}: {error}", path.display()),
                "Check the path of --key.",
            )
        })?;
        let file: KeyFile = serde_json::from_str(&text).map_err(|_| bad("isn't a key from vlyget-publish"))?;
        if file.purpose != purpose.name() {
            return Err(Error::new(
                Kind::Usage,
                format!("{} is a {} key, and this needs a {} key.", path.display(), file.purpose, purpose.name()),
                "They're kept apart so that losing one doesn't also lose the other.",
            ));
        }
        let public = unhex(&file.public).ok_or_else(|| bad("is damaged"))?;
        let passphrase = match std::env::var(PASSPHRASE_VARIABLE) {
            Ok(passphrase) if purpose == Purpose::Package => passphrase,
            _ => ask(&format!("Passphrase for {}: ", path.display()))?,
        };
        let private = SigningKey::from_pkcs8_encrypted_pem(&file.private, passphrase.as_bytes())
            .map_err(|_| Error::failed("The passphrase is wrong, or the key file is damaged.", "Try again."))?;
        if private.verifying_key().to_bytes() != public {
            return Err(bad("is damaged: its two halves don't belong together"));
        }
        Ok(Self { public: TrustedKey { purpose, public, owner: file.owner }, private })
    }

    pub fn sign(&self, bytes: &[u8]) -> [u8; 64] {
        self.private.sign(bytes).to_bytes()
    }
}

/// Makes a new one. Only the public half is shown.
pub fn generate(path: &Path, purpose: Purpose, owner: &str) -> Result<TrustedKey> {
    let folder = std::path::absolute(path).unwrap_or(path.into());
    if let Some(repo) = folder.ancestors().skip(1).find(|folder| folder.join(".git").exists()) {
        return Err(Error::new(
            Kind::Usage,
            format!("{} is a Git repository. A private key could end up in a commit there.", repo.display()),
            "Choose a folder outside of it with --out.",
        ));
    }
    if path.exists() {
        return Err(Error::new(
            Kind::Conflict,
            format!("{} already exists.", path.display()),
            "Choose another name. A key can't be brought back once it's gone.",
        ));
    }
    let passphrase = ask(&format!("Choose a passphrase of at least {SHORTEST_PASSPHRASE} characters: "))?;
    if passphrase.chars().count() < SHORTEST_PASSPHRASE {
        return Err(Error::new(Kind::Usage, "That passphrase is too short.", "A few random words together work well."));
    }
    if ask("The same again: ")? != passphrase {
        return Err(Error::new(Kind::Usage, "Those weren't the same.", "Try again."));
    }

    let failed = |error: String| Error::failed(format!("Could not make the key: {error}"), "Try again.");
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).map_err(|error| failed(error.to_string()))?;
    let private = SigningKey::from_bytes(&secret);
    secret.fill(0);
    let pem = private
        .to_pkcs8_encrypted_pem(passphrase.as_bytes(), LineEnding::LF)
        .map_err(|error| failed(error.to_string()))?;
    let public = private.verifying_key().to_bytes();
    let file = KeyFile {
        about: "A private key for signing VlyGet files. Keep it secret, and keep a backup.".into(),
        purpose: purpose.name().into(),
        owner: owner.into(),
        public: hex(&public),
        private: pem.to_string(),
    };
    let write = || {
        let mut to = std::fs::File::create_new(path)?;
        to.write_all(serde_json::to_string_pretty(&file)?.as_bytes())?;
        to.sync_all()
    };
    write()
        .map_err(|error: std::io::Error| Error::failed(format!("Could not write {}: {error}", path.display()), ""))?;
    Ok(TrustedKey { purpose, public, owner: owner.into() })
}

/// Without showing what's typed.
fn ask(question: &str) -> Result<String> {
    #[cfg(debug_assertions)]
    if vlyget_core::places::IS_FOR_TESTS
        && let Ok(passphrase) = std::env::var("VLYGET_TEST_PASSPHRASE")
    {
        return Ok(passphrase);
    }
    if !std::io::stdin().is_terminal() {
        return Err(Error::new(
            Kind::NeedsAnswer,
            "This needs a passphrase, and there's no terminal to type it in.",
            "Run it in a terminal yourself.",
        ));
    }
    eprint!("{question}");
    let _ = std::io::stderr().flush();
    rpassword::read_password()
        .map_err(|error| Error::failed(format!("Could not read the passphrase: {error}"), "Try again."))
}
