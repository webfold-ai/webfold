// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Platform lookups of the Chromium "Safe Storage" password that seeds the cookie AES key.
//!
//! Linux reads the password from the Secret Service keyring through the `secret-tool` CLI
//! (libsecret). macOS reads it from the login Keychain through `security`. Both sit behind
//! [`KeyringPassword`] so a caller, or a test, can supply the password without touching a store.

use std::{ffi::OsString, io::ErrorKind, process::Command};

use anyhow::{bail, Context, Result};

/// Which Chromium-family browser's Safe Storage entry to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromiumBrowser {
    Chrome,
    Chromium,
}

impl ChromiumBrowser {
    /// Human name of the keychain or keyring entry ("Chrome Safe Storage").
    pub fn safe_storage_label(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome Safe Storage",
            Self::Chromium => "Chromium Safe Storage",
        }
    }

    /// Value of the libsecret `application` attribute Chromium writes on Linux.
    fn secret_service_application(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Chromium => "chromium",
        }
    }
}

/// Source of the Safe Storage password. The password is raw bytes, used as PBKDF2 input.
pub trait KeyringPassword {
    /// Return the Safe Storage password for `browser`. An absent entry is an error, never an
    /// empty password.
    fn safe_storage_password(&self, browser: ChromiumBrowser) -> Result<Vec<u8>>;
}

/// Linux Secret Service lookup through `secret-tool lookup application <app>`.
#[derive(Debug, Default, Clone)]
pub struct SecretTool {
    /// When set, the `PATH` the child process resolves `secret-tool` against. `None` inherits
    /// the caller's `PATH`.
    search_path: Option<OsString>,
}

impl SecretTool {
    /// Use the `secret-tool` found on the inherited `PATH`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolve `secret-tool` against `search_path` instead of the inherited `PATH`.
    pub fn with_search_path(search_path: OsString) -> Self {
        Self {
            search_path: Some(search_path),
        }
    }
}

impl KeyringPassword for SecretTool {
    fn safe_storage_password(&self, browser: ChromiumBrowser) -> Result<Vec<u8>> {
        let application = browser.secret_service_application();
        let mut command = Command::new("secret-tool");
        command.args(["lookup", "application", application]);
        if let Some(path) = &self.search_path {
            command.env("PATH", path);
        }
        let output = command.output().map_err(|error| {
            if error.kind() == ErrorKind::NotFound {
                anyhow::anyhow!(
                    "`secret-tool` is not installed; the {} keyring entry cannot be read \
                     (install libsecret tools)",
                    browser.safe_storage_label()
                )
            } else {
                anyhow::Error::from(error).context("failed to run `secret-tool`")
            }
        })?;
        if !output.status.success() {
            bail!(
                "`secret-tool lookup application {application}` failed with {}: no {} keyring \
                 entry is available",
                output.status,
                browser.safe_storage_label()
            );
        }
        password_from_stdout(output.stdout, browser)
    }
}

/// macOS login Keychain lookup through `security find-generic-password -w -s <label>`.
#[derive(Debug, Default, Clone, Copy)]
pub struct MacKeychain;

impl KeyringPassword for MacKeychain {
    fn safe_storage_password(&self, browser: ChromiumBrowser) -> Result<Vec<u8>> {
        let label = browser.safe_storage_label();
        let output = Command::new("security")
            .args(["find-generic-password", "-w", "-s", label])
            .output()
            .with_context(|| format!("failed to run `security` for the {label} Keychain item"))?;
        if !output.status.success() {
            bail!(
                "`security find-generic-password -s '{label}'` failed with {}: the Keychain item \
                 is missing or access was denied",
                output.status
            );
        }
        password_from_stdout(output.stdout, browser)
    }
}

/// Both CLIs print the secret followed by one newline. Strip exactly that one newline, and treat
/// an empty secret as a missing entry.
fn password_from_stdout(mut stdout: Vec<u8>, browser: ChromiumBrowser) -> Result<Vec<u8>> {
    if stdout.last() == Some(&b'\n') {
        stdout.pop();
    }
    if stdout.is_empty() {
        bail!("the {} entry is empty", browser.safe_storage_label());
    }
    Ok(stdout)
}
