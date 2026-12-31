//! Entry metadata, provider capabilities, quotas, checksums, and health status.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::{DirId, DriveQuiltError, FileId, ProviderId, ProviderKind, ProviderPath};

/// Normalized entry kind across storage backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// Regular byte-stream file.
    File,
    /// Directory / folder / virtual prefix.
    Directory,
    /// Provider-native virtual document (e.g., Google Docs/Sheets/Slides).
    VirtualDocument,
    /// Symbolic link (never followed outside storage roots by default).
    Symlink,
}

/// Supported checksum digest algorithms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumAlgorithm {
    /// BLAKE3 (primary `DriveQuilt` integrity & deduplication hash).
    Blake3,
    /// SHA-256 (standard interoperability hash).
    Sha256,
    /// SHA-1 (legacy provider interop).
    Sha1,
    /// MD5 (legacy provider interop — not collision-resistant).
    Md5,
}

/// Typed checksum value paired with its algorithm.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Checksum {
    /// Hash algorithm.
    pub algorithm: ChecksumAlgorithm,
    /// Lowercase hexadecimal digest string.
    pub value: String,
}

impl Checksum {
    /// Creates a lowercase hex checksum.
    #[must_use]
    pub fn new(algorithm: ChecksumAlgorithm, value: impl Into<String>) -> Self {
        Self {
            algorithm,
            value: value.into().to_ascii_lowercase(),
        }
    }

    /// Convenience constructor for a BLAKE3 hex digest.
    #[must_use]
    pub fn blake3(hex: impl Into<String>) -> Self {
        Self::new(ChecksumAlgorithm::Blake3, hex)
    }
}

/// Normalized metadata for a file or directory entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryMetadata {
    /// Display name of the entry (final path segment).
    pub name: String,
    /// Provider-relative normalized path.
    pub path: ProviderPath,
    /// Kind of entry.
    pub kind: EntryKind,
    /// Exact byte size for files when known (`None` for directories or virtual docs).
    pub size_bytes: Option<u64>,
    /// Last modification timestamp when exposed by the provider.
    #[serde(with = "time::serde::rfc3339::option")]
    pub modified_at: Option<OffsetDateTime>,
    /// MIME content type hint if exposed.
    pub content_type: Option<String>,
    /// Provider `ETag` if exposed.
    pub etag: Option<String>,
    /// Strong checksum when exposed or computed locally.
    pub checksum: Option<Checksum>,
    /// Optional immutable file identifier (e.g., Google Drive `fileId`).
    pub file_id: Option<FileId>,
    /// Optional immutable directory identifier.
    pub dir_id: Option<DirId>,
}

/// Explicit capability descriptor reported honestly by each provider instance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct ProviderCapabilities {
    /// Supports reading file contents.
    pub read: bool,
    /// Supports writing/creating files.
    pub write: bool,
    /// Streaming writer can commit a new file without replacing a racing target.
    /// Unsupported filesystems may fail safely rather than weaken this guarantee.
    #[serde(default)]
    pub create_no_replace: bool,
    /// Supports listing directory contents.
    pub list: bool,
    /// Supports reading metadata (`stat`).
    pub stat: bool,
    /// Supports creating directories.
    pub create_dir: bool,
    /// Supports deleting files or empty directories.
    pub delete: bool,
    /// Supports native copy within the same provider.
    pub copy: bool,
    /// Supports native rename/move within the same provider.
    pub rename: bool,
    /// Supports byte-range reads.
    pub range_read: bool,
    /// Supports resumable upload sessions (future — Phase 2+).
    pub resumable_upload: bool,
    /// Supports multipart chunked uploads (future — Phase 2+).
    pub multipart_upload: bool,
    /// Supports server-side copy without streaming through client.
    pub server_side_copy: bool,
    /// Supports historical file versions (future).
    pub file_versioning: bool,
    /// Supports soft delete / trash recovery (future).
    pub trash_recovery: bool,
    /// Supports delta / change cursor notifications (future).
    pub change_notifications: bool,
    /// Supports automatic token refresh (future — `OAuth2` providers).
    pub auth_refresh: bool,
    /// Supports reporting storage quota usage.
    pub quota_reporting: bool,
    /// Exposes immutable provider-native file IDs (e.g., Google Drive).
    pub stable_file_ids: bool,
}

/// Availability status of a provider's reported storage quota.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaStatus {
    /// Fixed capacity quota was reported by the provider.
    Available,
    /// Provider does not enforce or expose a fixed capacity limit (e.g., pay-as-you-go / unlimited).
    Unlimited,
    /// Quota could not be determined or is not supported by this provider.
    #[default]
    Unknown,
}

/// Storage capacity quota information reported by a provider.
///
/// Fields are optional because some providers (e.g., S3 pay-as-you-go, memory backends,
/// or accounts without quota APIs) do not expose fixed capacity limits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotaInfo {
    /// Total nominal capacity in bytes, if fixed and known.
    pub total_bytes: Option<u64>,
    /// Currently used bytes, if known.
    pub used_bytes: Option<u64>,
    /// Available free bytes, if known.
    pub available_bytes: Option<u64>,
    /// `true` if quota is shared with non-file services (e.g., Google Gmail + Photos + Drive).
    pub is_shared: bool,
    /// Quota availability classification.
    #[serde(default)]
    pub status: QuotaStatus,
    /// UTC timestamp when this quota snapshot was retrieved.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub retrieved_at: Option<OffsetDateTime>,
}

/// Live health status of a registered storage provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProviderHealth {
    /// Provider is reachable and healthy.
    Online,
    /// Provider works but is experiencing latency, rate limits, or partial errors.
    Degraded {
        /// Reason for degraded status.
        reason: String,
    },
    /// Provider is offline or storage volume is disconnected.
    Offline {
        /// Reason for offline status.
        reason: String,
    },
    /// Credentials expired or revoked and require user re-authentication.
    NeedsReauth,
    /// Provider cannot be initialized or accessed.
    Unavailable {
        /// Reason for unavailability.
        reason: String,
    },
}

/// Summary descriptor for a registered provider instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDescriptor {
    /// Stable slug identifier.
    pub id: ProviderId,
    /// Human-readable display label.
    pub display_name: String,
    /// Backend category.
    pub kind: ProviderKind,
    /// Reported capability flags.
    pub capabilities: ProviderCapabilities,
    /// Human-readable location description (never contains credentials).
    pub location: String,
}

/// Independent failure-domain label used to ensure replicas land on distinct
/// physical or administrative failure boundaries (e.g., `local_disk`, `google_drive`, `b2`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FailureDomain(String);

impl FailureDomain {
    /// Creates a validated non-empty failure-domain label (trimmed of outer whitespace).
    pub fn new(raw: impl AsRef<str>) -> Result<Self, DriveQuiltError> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(DriveQuiltError::InvalidIdentifier {
                kind: "failure_domain",
                reason: "failure domain cannot be empty".to_owned(),
            });
        }
        if trimmed.chars().any(char::is_control) {
            return Err(DriveQuiltError::InvalidIdentifier {
                kind: "failure_domain",
                reason: "failure domain cannot contain control characters".to_owned(),
            });
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// Returns the failure-domain label as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FailureDomain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for FailureDomain {
    type Err = DriveQuiltError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for FailureDomain {
    type Error = DriveQuiltError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<FailureDomain> for String {
    fn from(domain: FailureDomain) -> Self {
        domain.0
    }
}
