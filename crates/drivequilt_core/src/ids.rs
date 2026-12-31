//! Strongly typed identifiers for providers, accounts, files, and directories.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::DriveQuiltError;

/// Maximum allowed byte length for a [`ProviderId`] slug.
pub const MAX_PROVIDER_ID_LEN: usize = 64;

/// Stable identifier for a registered storage provider instance (e.g., `documents`, `gdrive-work`).
///
/// Format rules:
/// - 1 to 64 ASCII characters
/// - Starts with lowercase ASCII letter or digit (`a..=z`, `0..=9`)
/// - Contains only lowercase ASCII letters, digits, hyphens (`-`), or underscores (`_`)
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProviderId(String);

impl ProviderId {
    /// Parses and validates a provider identifier slug.
    pub fn new(raw: impl AsRef<str>) -> Result<Self, DriveQuiltError> {
        let s = raw.as_ref();
        if s.is_empty() {
            return Err(DriveQuiltError::InvalidProviderId {
                value: s.to_owned(),
                reason: "provider id cannot be empty".to_owned(),
            });
        }
        if s.len() > MAX_PROVIDER_ID_LEN {
            return Err(DriveQuiltError::InvalidProviderId {
                value: s.to_owned(),
                reason: format!("provider id exceeds maximum length of {MAX_PROVIDER_ID_LEN}"),
            });
        }
        let mut bytes = s.bytes();
        let Some(first) = bytes.next() else {
            return Err(DriveQuiltError::InvalidProviderId {
                value: s.to_owned(),
                reason: "provider id cannot be empty".to_owned(),
            });
        };
        if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
            return Err(DriveQuiltError::InvalidProviderId {
                value: s.to_owned(),
                reason: "provider id must start with a lowercase ASCII letter or digit".to_owned(),
            });
        }
        if !bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') {
            return Err(DriveQuiltError::InvalidProviderId {
                value: s.to_owned(),
                reason: "provider id may only contain lowercase ASCII letters, digits, '-' or '_'"
                    .to_owned(),
            });
        }
        Ok(Self(s.to_owned()))
    }

    /// Returns the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ProviderId {
    type Err = DriveQuiltError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for ProviderId {
    type Error = DriveQuiltError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<ProviderId> for String {
    fn from(id: ProviderId) -> Self {
        id.0
    }
}

/// Immutable identifier for a connected storage account instance (`UUIDv7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AccountId(Uuid);

impl AccountId {
    /// Generates a new time-ordered `UUIDv7` account identifier.
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    /// Wraps an existing UUID.
    #[must_use]
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// Returns the inner UUID.
    #[must_use]
    pub const fn as_uuid(&self) -> Uuid {
        self.0
    }
}

impl Default for AccountId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// Opaque provider-scoped file identifier (e.g., Google Drive `fileId` or content-addressed key).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FileId(String);

impl FileId {
    /// Wraps a non-empty file identifier.
    pub fn new(raw: impl Into<String>) -> Result<Self, DriveQuiltError> {
        let s = raw.into();
        if s.is_empty() {
            return Err(DriveQuiltError::InvalidIdentifier {
                kind: "file_id",
                reason: "identifier cannot be empty".to_owned(),
            });
        }
        Ok(Self(s))
    }

    /// Returns the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Opaque provider-scoped directory identifier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DirId(String);

impl DirId {
    /// Wraps a non-empty directory identifier.
    pub fn new(raw: impl Into<String>) -> Result<Self, DriveQuiltError> {
        let s = raw.into();
        if s.is_empty() {
            return Err(DriveQuiltError::InvalidIdentifier {
                kind: "dir_id",
                reason: "identifier cannot be empty".to_owned(),
            });
        }
        Ok(Self(s))
    }

    /// Returns the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DirId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Storage backend category supported by `DriveQuilt` (implemented + planned).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// Local filesystem, external HDD, USB drive, or SD card rooted at a configured directory.
    LocalFs,
    /// Deterministic in-memory storage backend for testing and development.
    Memory,
    /// Google Drive (planned — Phase 2).
    GoogleDrive,
    /// Alpha Cloud personal storage server (planned — Phase 2).
    AlphaCloud,
    /// Microsoft `OneDrive` (planned — Phase 8).
    OneDrive,
    /// Dropbox (planned — Phase 8).
    Dropbox,
    /// Amazon S3 or S3-compatible object store (planned — Phase 8).
    S3,
    /// Cloudflare R2 (planned — Phase 8).
    CloudflareR2,
    /// Backblaze B2 (planned — Phase 8).
    BackblazeB2,
    /// `WebDAV` server (planned — Phase 8).
    WebDav,
    /// SFTP server (planned — Phase 8).
    Sftp,
    /// SMB file share (planned — Phase 8).
    Smb,
    /// Read-only HTTP endpoint (planned — Phase 8).
    Http,
    /// FTP server with explicit plaintext warning (planned — Phase 8).
    Ftp,
    /// Any backend exposed through the supervised loopback `rclone` RC engine (70+ cloud providers).
    Rclone,
}

impl ProviderKind {
    /// Returns a human-readable identifier label for CLI/UI output.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::LocalFs => "local_fs",
            Self::Memory => "memory",
            Self::GoogleDrive => "google_drive",
            Self::AlphaCloud => "alpha_cloud",
            Self::OneDrive => "onedrive",
            Self::Dropbox => "dropbox",
            Self::S3 => "s3",
            Self::CloudflareR2 => "cloudflare_r2",
            Self::BackblazeB2 => "backblaze_b2",
            Self::WebDav => "webdav",
            Self::Sftp => "sftp",
            Self::Smb => "smb",
            Self::Http => "http",
            Self::Ftp => "ftp",
            Self::Rclone => "rclone",
        }
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
