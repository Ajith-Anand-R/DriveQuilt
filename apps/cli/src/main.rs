//! `DriveQuilt` CLI (`drivequilt`) — Phase 2 storage & cloud manager interface.
//!
//! Structured logs and progress are written exclusively to `stderr`.
//! Command results and `--json` payloads are written cleanly to `stdout`.

mod backup_cmds;
mod cloud_cmds;
mod copy_cmds;
mod metadata_cmds;
mod pool_cmds;
mod rclone_cmds;
mod stream_cmds;
mod sync_cmds;
mod transfer_cmds;
mod vault_cmds;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Args, Parser, Subcommand, ValueEnum};
use cloud_cmds::{
    DEFAULT_GOOGLE_CLIENT_NAME, ProviderListItem, cmd_add_gdrive, cmd_add_webdav,
    cmd_auth_configure, cmd_auth_status, cmd_provider_health, cmd_provider_login,
    cmd_provider_logout, cmd_provider_quota, cmd_storage_summary, load_registry, write_json,
    write_stdout,
};
use drivequilt_auth::{CredentialStore, GoogleDriveScope, OsKeyringStore};
use drivequilt_core::{
    DEFAULT_BUFFER_SIZE, DriveQuiltError, DriveQuiltResult, EntryKind, OverwritePolicy, ProviderId,
    ProviderPath, TransferOptions, VirtualPath,
};
use drivequilt_storage::{
    DriveQuiltConfig, LocalFsProvider, LocalProviderConfig, NetworkPolicy, ProgressCallback,
    StorageProvider, TransferEndpoint, copy_between_providers, default_config_path,
    download_to_local_file, upload_local_file,
};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

/// `DriveQuilt` — One App. All Your Storage.
#[derive(Debug, Parser)]
#[command(
    name = "drivequilt",
    version,
    about = "One App. All Your Storage. (Phase 4 cloud, search & durable transfer CLI)",
    after_help = "Examples:\n  drivequilt auth configure\n  drivequilt provider add-gdrive personal\n  drivequilt provider login personal\n  drivequilt provider add-webdav alpha-cloud https://cloud.example/dav --username you --alpha-cloud\n  drivequilt storage summary\n  drivequilt copy /personal/report.pdf /alpha-cloud/report.pdf"
)]
struct Cli {
    /// Override configuration file path (defaults to OS config directory or `DRIVEQUILT_CONFIG`).
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Override metadata SQLite database path (defaults to OS data dir or `DRIVEQUILT_DB`).
    #[arg(long, global = true)]
    db: Option<PathBuf>,

    /// Emit machine-readable JSON output to stdout where supported.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Print version and build metadata.
    Version,

    /// Manage `OAuth2` client configuration and authentication status.
    Auth {
        #[command(subcommand)]
        command: AuthCommands,
    },

    /// Manage connected storage providers.
    Provider {
        #[command(subcommand)]
        command: ProviderCommands,
    },

    /// Show combined storage capacity summary across connected accounts.
    Storage {
        #[command(subcommand)]
        command: StorageCommands,
    },

    /// Create and use intelligent storage pools across multiple accounts.
    Pool {
        #[command(subcommand)]
        command: PoolCommands,
    },

    /// Configure and execute safe backup and bidirectional sync jobs.
    Sync {
        #[command(subcommand)]
        command: SyncCommands,
    },

    /// Inspect and discover backends from the supervised loopback `rclone` engine.
    Rclone {
        #[command(subcommand)]
        command: RcloneCommands,
    },

    /// Manage client-side encrypted vaults (`XChaCha20-Poly1305` + `Argon2id`).
    Vault {
        #[command(subcommand)]
        command: VaultCommands,
    },

    /// Stream a media file over a loopback-only, token-authenticated HTTP range server.
    Stream {
        /// Virtual path of the media file (e.g., `/media/clip.mp4`).
        path: String,
        /// Launch the system default media player with the ephemeral loopback URL.
        #[arg(long)]
        open: bool,
        /// Automatically stop streaming after this many seconds (default: until Ctrl+C).
        #[arg(long)]
        timeout_secs: Option<u64>,
    },

    /// Index metadata from one virtual path or all online providers into `SQLite` + FTS5.
    Index {
        /// Optional virtual path (defaults to all online providers).
        path: Option<String>,
        /// Tiered indexing depth (`shallow` default; `content` computes `blake3` fingerprint).
        #[arg(long, value_enum, default_value_t = IndexModeArg::Shallow)]
        mode: IndexModeArg,
        /// Number of entries committed per `SQLite` transaction.
        #[arg(long, default_value_t = drivequilt_metadata::DEFAULT_BATCH_SIZE)]
        batch_size: usize,
        /// Keep previously indexed entries even if missing from this scan.
        #[arg(long)]
        no_prune: bool,
    },

    /// Search indexed files globally via `SQLite` FTS5 (works offline).
    Search {
        /// Query string (supports `ext:`, `account:`, `kind:`, `size:`, `offline:`, `trashed:`).
        query: String,
        /// Maximum results returned per page (`1..=100`).
        #[arg(long, default_value_t = metadata_cmds::default_search_limit())]
        limit: usize,
        /// Result offset for pagination.
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },

    /// Display metadata database statistics, duplicate candidates, and disk usage.
    Stats,

    /// Find previously verified copies and size candidates from the local index.
    Copies {
        /// Indexed virtual file path. Lookup works even when storage is offline.
        #[arg(required_unless_present = "entry_id", conflicts_with = "entry_id")]
        path: Option<String>,
        /// Indexed search row ID, for providers allowing duplicate filenames.
        #[arg(long)]
        entry_id: Option<i64>,
        /// Explicitly read the entire file and persist a full content verification.
        /// This may download cloud content; omit for a cached-only lookup.
        #[arg(long)]
        verify: bool,
    },

    /// Preview additional copies; --apply explicitly queues the reviewed operations.
    ManageCopies {
        /// Indexed virtual source file. Verify it with `copies --verify` first.
        #[arg(required_unless_present = "entry_id", conflicts_with = "entry_id")]
        path: Option<String>,
        /// Indexed row ID, for ambiguous provider filenames.
        #[arg(long)]
        entry_id: Option<i64>,
        /// Exact destination filename. Repeat for up to 32 destinations.
        #[arg(long = "to", required = true)]
        destinations: Vec<String>,
        /// Recheck and atomically queue all destinations (does not start transfers).
        #[arg(long)]
        apply: bool,
    },

    /// List namespace root or entries inside a virtual directory.
    Ls {
        #[arg(default_value = "/")]
        path: String,
    },

    /// Retrieve metadata for a virtual file or directory.
    Stat { path: String },

    /// Create a directory inside a registered provider.
    Mkdir { path: String },

    /// Upload a local OS file into a registered provider.
    Upload {
        local_src: PathBuf,
        virtual_dst: String,
        #[command(flatten)]
        transfer: TransferFlags,
    },

    /// Download a file from a registered provider to a local OS path.
    Download {
        virtual_src: String,
        local_dst: PathBuf,
        #[command(flatten)]
        transfer: TransferFlags,
    },

    /// Copy a file between providers or within the same provider.
    Copy {
        src: String,
        dst: String,
        #[command(flatten)]
        transfer: TransferFlags,
    },

    /// Safely move a file across or within providers via durable journal (verify BLAKE3 before delete).
    Move {
        src: String,
        dst: String,
        #[arg(long)]
        overwrite: bool,
        #[arg(long, conflicts_with = "overwrite")]
        skip: bool,
        #[arg(long, default_value_t = DEFAULT_BUFFER_SIZE)]
        buffer_size: usize,
    },

    /// Manage the persistent `SQLite`-backed transfer queue.
    Transfer {
        #[command(subcommand)]
        command: TransferCommands,
    },

    /// Rename or move a file within the same provider.
    Rename {
        src: String,
        dst: String,
        #[arg(long)]
        overwrite: bool,
        #[arg(long, conflicts_with = "overwrite")]
        skip: bool,
    },

    /// Delete a file or empty directory (requires --yes confirmation).
    Delete {
        path: String,
        #[arg(long)]
        dir: bool,
        #[arg(long)]
        yes: bool,
    },

    /// Inspect configuration, provider health, and runtime environment.
    Doctor,
}

#[derive(Debug, Subcommand)]
enum AuthCommands {
    /// Interactively configure a Bring-Your-Own Google Desktop OAuth client ID in OS keyring.
    Configure {
        #[arg(long, default_value = DEFAULT_GOOGLE_CLIENT_NAME)]
        client_name: String,
    },
    /// Show OS credential vault availability and non-secret auth state for all cloud accounts.
    Status,
}

#[derive(Debug, Subcommand)]
enum StorageCommands {
    /// Display combined storage quota summary (marks incomplete/shared estimates honestly).
    Summary,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PoolModeArg {
    Namespace,
    IntelligentPool,
    Protection,
}

impl PoolModeArg {
    const fn to_core(self) -> drivequilt_core::PoolMode {
        match self {
            Self::Namespace => drivequilt_core::PoolMode::Namespace,
            Self::IntelligentPool => drivequilt_core::PoolMode::IntelligentPool,
            Self::Protection => drivequilt_core::PoolMode::Protection,
        }
    }
}

#[derive(Debug, Subcommand)]
enum PoolCommands {
    /// List configured storage pools and their deduplicated capacity.
    List,
    /// Create a new storage pool spanning multiple accounts.
    Create {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, value_enum, default_value_t = PoolModeArg::IntelligentPool)]
        mode: PoolModeArg,
        #[arg(long, default_value = "mfs")]
        policy: String,
        #[arg(long, default_value_t = 1)]
        min_replicas: u32,
        #[arg(long, default_value_t = true)]
        distinct_failure_domains: bool,
        #[arg(long, value_delimiter = ',')]
        members: Vec<String>,
        #[arg(long, default_value_t = 0)]
        reserve_bytes: u64,
    },
    /// Add or update a member account inside a storage pool.
    AddMember {
        pool_id: String,
        account_id: String,
        #[arg(long, default_value_t = 0)]
        priority: i32,
        #[arg(long, default_value_t = 0)]
        reserve_bytes: u64,
        #[arg(long)]
        failure_domain: Option<String>,
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        #[arg(long)]
        max_file_size_bytes: Option<u64>,
    },
    /// Safely remove a member account from a pool (never deletes files).
    RemoveMember { pool_id: String, account_id: String },
    /// Delete a pool definition (never deletes user files).
    Delete { pool_id: String },
    /// Inspect pool health and deduplicated capacity across members.
    Health { pool_id: String },
    /// Explain which account would receive a file without uploading it.
    Route {
        pool_id: String,
        name: String,
        #[arg(long)]
        size_bytes: Option<u64>,
        #[arg(long)]
        parent: Option<String>,
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
    },
    /// Upload a local file directly into a pool using its placement policy.
    Put {
        pool_id: String,
        local_src: PathBuf,
        pool_path: String,
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        #[command(flatten)]
        transfer: TransferFlags,
    },
    /// Browse merged directory contents across all pool members (with offline cache fallback).
    Ls {
        pool_id: String,
        #[arg(default_value = "/")]
        path: String,
    },
    /// Locate which provider(s) currently hold a pooled file.
    Locate { pool_id: String, pool_path: String },
    /// Download a pooled file from the first online provider holding it.
    Get {
        pool_id: String,
        pool_path: String,
        local_dst: PathBuf,
        #[command(flatten)]
        transfer: TransferFlags,
    },
    /// Run read-only 3-stage `BLAKE3` duplicate detection across indexed providers.
    Duplicates,
    /// Inspect replica protection status for a pooled file path.
    Protection { pool_id: String, pool_path: String },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SyncModeArg {
    OneWayBackup,
    Bidirectional,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum DeletePolicyArg {
    Preserve,
    TrashOrArchive,
    Mirror,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ConflictResArg {
    #[value(name = "keep-local")]
    Local,
    #[value(name = "keep-remote")]
    Remote,
    #[value(name = "keep-both")]
    Both,
}

#[derive(Debug, Subcommand)]
enum RcloneCommands {
    /// Show detected `rclone` binary version, runtime, and zero-plaintext config status.
    Status {
        #[arg(long)]
        binary: Option<PathBuf>,
    },
    /// List all storage backends supported by the detected `rclone` binary.
    Backends {
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        binary: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum BackupBackendArg {
    Native,
    Rclone,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum RestoreConflictArg {
    Rename,
    Skip,
    Overwrite,
}

#[derive(Debug, Subcommand)]
enum SyncCommands {
    /// List configured sync and backup pairs.
    List,
    /// Create a new sync/backup pair (defaults to preserving deletions safely).
    Create {
        id: String,
        local_root: PathBuf,
        remote_account: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "")]
        remote_root: String,
        #[arg(long, value_enum, default_value_t = SyncModeArg::OneWayBackup)]
        mode: SyncModeArg,
        #[arg(long, value_enum, default_value_t = DeletePolicyArg::Preserve)]
        delete_policy: DeletePolicyArg,
        #[arg(long, value_delimiter = ',')]
        ignore: Vec<String>,
        #[arg(long, default_value_t = 20)]
        delete_guard_pct: u8,
    },
    /// Preview proposed sync changes without modifying any files or DB state.
    Preview { pair_id: String },
    /// Execute a sync pair run.
    Run {
        pair_id: String,
        #[arg(long)]
        allow_large_delete: bool,
    },
    /// Pause a sync pair.
    Pause { pair_id: String },
    /// Resume a paused sync pair.
    Resume { pair_id: String },
    /// Inspect sync run history.
    History {
        pair_id: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// List unresolved (or all) sync conflicts.
    Conflicts {
        pair_id: String,
        #[arg(long)]
        all: bool,
    },
    /// Resolve a recorded sync conflict explicitly.
    Resolve {
        pair_id: String,
        conflict_id: String,
        #[arg(value_enum)]
        resolution: ConflictResArg,
    },
    /// Delete a sync pair configuration (never deletes files).
    Delete { pair_id: String },
    /// Configure an automatic backup schedule, watcher debounce, retention, and engine.
    Schedule {
        pair_id: String,
        #[arg(long, default_value_t = drivequilt_sync::DEFAULT_BACKUP_INTERVAL_SECS)]
        interval_secs: u64,
        #[arg(long)]
        watch: bool,
        #[arg(long, default_value_t = drivequilt_sync::DEFAULT_DEBOUNCE_SECS)]
        debounce_secs: u64,
        #[arg(long, value_enum, default_value_t = BackupBackendArg::Native)]
        backend: BackupBackendArg,
        #[arg(long, default_value_t = drivequilt_sync::DEFAULT_RETENTION_KEEP_VERSIONS)]
        keep: u32,
        #[arg(long, default_value_t = drivequilt_sync::DEFAULT_RETENTION_MAX_AGE_DAYS)]
        max_age_days: u32,
        #[arg(long)]
        verify: bool,
        #[arg(long, default_value_t = drivequilt_sync::DEFAULT_MAX_RETRIES)]
        max_retries: u32,
    },
    /// Remove an automatic backup schedule (existing snapshots remain intact).
    Unschedule { pair_id: String },
    /// List all configured automatic backup schedules.
    Schedules,
    /// Run the automatic backup scheduler loop until Ctrl+C (or once with `--once`).
    Daemon {
        #[arg(long)]
        once: bool,
        #[arg(long, default_value_t = 15)]
        poll_secs: u64,
    },
    /// List point-in-time recovery snapshots for a backup pair.
    Snapshots {
        pair_id: String,
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Capture an immutable recovery snapshot for a backup pair.
    SnapshotCreate {
        pair_id: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        deep_hash: bool,
    },
    /// Verify integrity of a recovery snapshot (`--deep` recomputes BLAKE3).
    SnapshotVerify {
        snapshot_id: String,
        #[arg(long)]
        deep: bool,
    },
    /// Prune expired snapshots according to retention policy (always keeps >= 1).
    SnapshotPrune {
        pair_id: String,
        #[arg(long)]
        keep: Option<u32>,
        #[arg(long)]
        max_age_days: Option<u32>,
    },
    /// Restore all or selected files from a snapshot with BLAKE3 verification.
    Restore {
        snapshot_id: String,
        #[arg(long)]
        to: PathBuf,
        #[arg(long)]
        path: Option<String>,
        #[arg(long, value_enum, default_value_t = RestoreConflictArg::Rename)]
        conflict: RestoreConflictArg,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        no_verify: bool,
    },
    /// List recovery restore audit history for a backup pair.
    Restores {
        pair_id: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

#[derive(Debug, Subcommand)]
enum VaultCommands {
    /// Initialize a new encrypted vault directory with an offline recovery key.
    Init {
        vault_dir: PathBuf,
        /// Environment variable containing the new passphrase (prompts interactively if omitted).
        #[arg(long)]
        passphrase_env: Option<String>,
    },
    /// Show non-secret vault metadata and encrypted file statistics.
    Status { vault_dir: PathBuf },
    /// List encrypted files inside the vault.
    List { vault_dir: PathBuf },
    /// Encrypt and verify a local file into the vault (preserves the original file).
    Encrypt {
        vault_dir: PathBuf,
        input_file: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        passphrase_env: Option<String>,
    },
    /// Authenticate and decrypt an encrypted vault file to a new output path.
    Decrypt {
        vault_dir: PathBuf,
        encrypted: String,
        output_file: PathBuf,
        #[arg(long)]
        passphrase_env: Option<String>,
        #[arg(long)]
        recovery_key_env: Option<String>,
    },
    /// Verify AEAD integrity of an encrypted vault file without emitting plaintext.
    Verify {
        vault_dir: PathBuf,
        encrypted: String,
        #[arg(long)]
        passphrase_env: Option<String>,
    },
    /// Rotate the vault passphrase by re-wrapping the DEK (no file re-encryption required).
    RotatePassphrase {
        vault_dir: PathBuf,
        #[arg(long)]
        old_passphrase_env: Option<String>,
        #[arg(long)]
        new_passphrase_env: Option<String>,
    },
    /// Recover an encrypted file using the offline recovery key.
    Recover {
        vault_dir: PathBuf,
        encrypted: String,
        output_file: PathBuf,
        #[arg(long)]
        recovery_key_env: String,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TransferOpArg {
    Copy,
    Move,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TransferStateArg {
    Queued,
    Running,
    Verifying,
    Completed,
    Paused,
    Failed,
    Cancelled,
}

impl TransferStateArg {
    const fn to_db(self) -> drivequilt_metadata::TransferJobState {
        use drivequilt_metadata::TransferJobState as S;
        match self {
            Self::Queued => S::Queued,
            Self::Running => S::Running,
            Self::Verifying => S::Verifying,
            Self::Completed => S::Completed,
            Self::Paused => S::Paused,
            Self::Failed => S::Failed,
            Self::Cancelled => S::Cancelled,
        }
    }
}

#[derive(Debug, Subcommand)]
enum TransferCommands {
    /// List jobs in the durable transfer journal.
    List {
        #[arg(long, value_enum)]
        state: Option<TransferStateArg>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Enqueue a durable `copy` or `move` job without executing it yet.
    Enqueue {
        #[arg(value_enum)]
        op: TransferOpArg,
        src: String,
        dst: String,
        #[arg(long)]
        overwrite: bool,
        #[arg(long, conflicts_with = "overwrite")]
        skip: bool,
    },
    /// Execute all ready queued jobs using bounded concurrency and `backon` retries.
    Run {
        #[arg(long, default_value_t = 4)]
        concurrency: usize,
        #[arg(long, default_value_t = 2)]
        per_provider: usize,
        #[arg(long, default_value_t = 3)]
        max_retries: u32,
        #[arg(long, default_value_t = DEFAULT_BUFFER_SIZE)]
        buffer_size: usize,
    },
    /// Pause a queued or running job.
    Pause { id: String },
    /// Resume a paused job.
    Resume { id: String },
    /// Cancel a pending/running/paused job.
    Cancel { id: String },
    /// Requeue a failed or cancelled job for retry.
    Retry { id: String },
    /// Delete finished (`completed`, `failed`, `cancelled`) jobs from the journal.
    Clear,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum IndexModeArg {
    /// Fast metadata-only scan (names, paths, sizes, timestamps).
    Shallow,
    /// Metadata plus fast partial/full `blake3` content identity fingerprint.
    Content,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum DriveScopeArg {
    /// Restricted access (`drive.file`): files created/opened by `DriveQuilt` only (default).
    DriveFile,
    /// Full access (`drive`): full read/write access to all Drive files.
    Drive,
}

#[derive(Debug, Subcommand)]
enum ProviderCommands {
    /// Register a local filesystem root as a storage provider.
    AddLocal {
        id: String,
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },

    /// Register a Google Drive account (run `provider login <id>` afterward).
    AddGdrive {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, value_enum, default_value_t = DriveScopeArg::DriveFile)]
        scope: DriveScopeArg,
        #[arg(long)]
        drive_id: Option<String>,
        #[arg(long, default_value = DEFAULT_GOOGLE_CLIENT_NAME)]
        client_name: String,
    },

    /// Register a `WebDAV` or Alpha Cloud provider (prompts password interactively).
    AddWebdav {
        id: String,
        endpoint: String,
        #[arg(long)]
        username: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "/")]
        root: String,
        #[arg(long)]
        allow_insecure_http: bool,
        #[arg(long)]
        alpha_cloud: bool,
    },

    /// Register an S3, Cloudflare R2, or Backblaze B2 provider (prompts secret key into OS keyring).
    AddS3 {
        id: String,
        bucket: String,
        #[arg(long, default_value = "us-east-1")]
        region: String,
        #[arg(long)]
        access_key_id: String,
        #[arg(long)]
        endpoint: Option<String>,
        #[arg(long, default_value = "/")]
        root: String,
        #[arg(long, default_value = "s3")]
        flavor: String,
        #[arg(long)]
        path_style: bool,
        #[arg(long)]
        allow_insecure_http: bool,
        #[arg(long)]
        name: Option<String>,
    },

    /// Register an SFTP server (strict host-key verification enabled by default).
    AddSftp {
        id: String,
        host: String,
        #[arg(long, default_value_t = 22)]
        port: u16,
        #[arg(long)]
        username: String,
        #[arg(long, default_value = "/")]
        root: String,
        #[arg(long)]
        key_path: Option<PathBuf>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        insecure_skip_host_key: bool,
    },

    /// Register a read-only HTTP(S) endpoint.
    AddHttp {
        id: String,
        endpoint: String,
        #[arg(long, default_value = "/")]
        root: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        with_token: bool,
        #[arg(long)]
        allow_insecure_http: bool,
    },

    /// Register an FTP / FTPS server (requires `--allow-insecure-plaintext` for plain FTP).
    AddFtp {
        id: String,
        host: String,
        #[arg(long, default_value_t = 21)]
        port: u16,
        #[arg(long)]
        username: String,
        #[arg(long, default_value = "/")]
        root: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        allow_insecure_plaintext: bool,
    },

    /// Register any of 70+ `rclone`-backed cloud providers (secrets stored strictly in OS keyring).
    AddRclone {
        id: String,
        #[arg(long)]
        backend: String,
        #[arg(long, default_value = "")]
        root: String,
        #[arg(long)]
        name: Option<String>,
        /// Non-secret backend option as `key=value` (repeatable).
        #[arg(long = "option")]
        options: Vec<String>,
        /// Secret backend option key name to prompt securely into OS keyring (repeatable).
        #[arg(long = "secret")]
        secret_keys: Vec<String>,
        #[arg(long)]
        no_obscure: bool,
        #[arg(long)]
        rclone_binary: Option<PathBuf>,
    },

    /// Authorize a Google Drive account via system browser `OAuth2` PKCE loopback flow.
    Login { id: String },

    /// Re-authorize an existing cloud account without losing its local provider ID.
    Reconnect { id: String },

    /// Revoke and delete local vault credentials (never deletes remote files).
    Logout { id: String },

    /// Retrieve storage quota for a provider.
    Quota { id: String },

    /// Check live health status for one or all providers.
    Health { id: Option<String> },

    /// List all configured storage providers and their health status.
    List,

    /// Unregister a configured storage provider (never deletes user files).
    Remove { id: String },

    /// Display detailed capabilities, location, health, and quota info for a provider.
    Info { id: String },
}

#[derive(Debug, Args)]
struct TransferFlags {
    #[arg(long)]
    overwrite: bool,
    #[arg(long, conflicts_with = "overwrite")]
    skip: bool,
    #[arg(long, default_value_t = DEFAULT_BUFFER_SIZE)]
    buffer_size: usize,
    #[arg(long)]
    no_verify: bool,
}

impl TransferFlags {
    fn to_options(&self) -> TransferOptions {
        let overwrite = if self.overwrite {
            OverwritePolicy::Overwrite
        } else if self.skip {
            OverwritePolicy::Skip
        } else {
            OverwritePolicy::Fail
        };
        TransferOptions {
            buffer_size: self.buffer_size,
            overwrite,
            verify_blake3: !self.no_verify,
        }
    }
}

#[derive(Serialize)]
struct VersionOutput {
    name: &'static str,
    version: &'static str,
    edition: &'static str,
    target: &'static str,
    os: &'static str,
    arch: &'static str,
}

#[derive(Serialize)]
struct DoctorReport {
    config_path: String,
    config_exists: bool,
    schema_version: u32,
    provider_count: usize,
    healthy_count: usize,
    unhealthy_count: usize,
    os: &'static str,
    arch: &'static str,
    providers: Vec<ProviderListItem>,
}

fn make_progress_cb(enabled: bool) -> Option<ProgressCallback> {
    if !enabled {
        return None;
    }
    Some(Arc::new(|p: drivequilt_core::TransferProgress| {
        let mut err = std::io::stderr().lock();
        if let Some(total) = p.total_bytes
            && total > 0
        {
            let pct = p.bytes_transferred.saturating_mul(100) / total;
            let _ = write!(
                err,
                "\rProgress: {}/{} bytes ({pct}%)",
                p.bytes_transferred, total
            );
        } else {
            let _ = write!(err, "\rProgress: {} bytes", p.bytes_transferred);
        }
        let _ = err.flush();
    }))
}

fn overwrite_from_flags(overwrite: bool, skip: bool) -> OverwritePolicy {
    if overwrite {
        OverwritePolicy::Overwrite
    } else if skip {
        OverwritePolicy::Skip
    } else {
        OverwritePolicy::Fail
    }
}

fn load_ctx(
    config_path: &std::path::Path,
) -> DriveQuiltResult<(
    DriveQuiltConfig,
    drivequilt_storage::StorageRegistry,
    Vec<ProviderListItem>,
)> {
    let cfg = DriveQuiltConfig::load_from(config_path)?;
    let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
    let http = NetworkPolicy::default().build_http_client()?;
    let (registry, unavail) = load_registry(&cfg, &store, &http);
    Ok((cfg, registry, unavail))
}

#[allow(clippy::too_many_lines)]
async fn run_command(cli: Cli) -> DriveQuiltResult<()> {
    let config_path = match cli.config {
        Some(p) => p,
        None => default_config_path()?,
    };
    let cancel = CancellationToken::new();
    let json = cli.json;

    match cli.command {
        Commands::Version => cmd_version(json),
        Commands::Auth { command } => match command {
            AuthCommands::Configure { client_name } => cmd_auth_configure(&client_name, json),
            AuthCommands::Status => cmd_auth_status(&config_path, json),
        },
        Commands::Provider { command } => cmd_provider(&config_path, command, json).await,
        Commands::Storage {
            command: StorageCommands::Summary,
        } => cmd_storage_summary(&config_path, json).await,
        Commands::Pool { command } => match command {
            PoolCommands::List => {
                pool_cmds::cmd_pool_list(&config_path, cli.db.as_deref(), json).await
            }
            PoolCommands::Create {
                id,
                name,
                mode,
                policy,
                min_replicas,
                distinct_failure_domains,
                members,
                reserve_bytes,
            } => {
                pool_cmds::cmd_pool_create(&pool_cmds::PoolCreateParams {
                    config_path: &config_path,
                    db_override: cli.db.as_deref(),
                    id: &id,
                    name: name.as_deref(),
                    mode: mode.to_core(),
                    policy: &policy,
                    min_replicas,
                    distinct_failure_domains,
                    members: &members,
                    reserve_bytes,
                    json,
                })
                .await
            }
            PoolCommands::AddMember {
                pool_id,
                account_id,
                priority,
                reserve_bytes,
                failure_domain,
                tags,
                max_file_size_bytes,
            } => {
                pool_cmds::cmd_pool_add_member(&pool_cmds::PoolAddMemberParams {
                    config_path: &config_path,
                    db_override: cli.db.as_deref(),
                    pool_id: &pool_id,
                    account_id: &account_id,
                    priority,
                    reserve_bytes,
                    failure_domain: failure_domain.as_deref(),
                    tags: &tags,
                    max_file_size_bytes,
                    json,
                })
                .await
            }
            PoolCommands::RemoveMember {
                pool_id,
                account_id,
            } => {
                pool_cmds::cmd_pool_remove_member(
                    &config_path,
                    cli.db.as_deref(),
                    &pool_id,
                    &account_id,
                    json,
                )
                .await
            }
            PoolCommands::Delete { pool_id } => {
                pool_cmds::cmd_pool_delete(&config_path, cli.db.as_deref(), &pool_id, json).await
            }
            PoolCommands::Health { pool_id } => {
                pool_cmds::cmd_pool_health(&config_path, cli.db.as_deref(), &pool_id, json).await
            }
            PoolCommands::Route {
                pool_id,
                name,
                size_bytes,
                parent,
                tags,
            } => {
                pool_cmds::cmd_pool_route(
                    &config_path,
                    &pool_id,
                    &name,
                    size_bytes,
                    parent.as_deref(),
                    &tags,
                    json,
                )
                .await
            }
            PoolCommands::Put {
                pool_id,
                local_src,
                pool_path,
                tags,
                transfer,
            } => {
                let opts = transfer.to_options();
                pool_cmds::cmd_pool_put(&pool_cmds::PoolPutParams {
                    config_path: &config_path,
                    db_override: cli.db.as_deref(),
                    pool_id: &pool_id,
                    local_src: &local_src,
                    pool_path: &pool_path,
                    required_tags: &tags,
                    overwrite: opts.overwrite,
                    buffer_size: opts.buffer_size,
                    verify_blake3: opts.verify_blake3,
                    json,
                })
                .await
            }
            PoolCommands::Ls { pool_id, path } => {
                pool_cmds::cmd_pool_ls(&config_path, cli.db.as_deref(), &pool_id, &path, json).await
            }
            PoolCommands::Locate { pool_id, pool_path } => {
                pool_cmds::cmd_pool_locate(
                    &config_path,
                    cli.db.as_deref(),
                    &pool_id,
                    &pool_path,
                    json,
                )
                .await
            }
            PoolCommands::Get {
                pool_id,
                pool_path,
                local_dst,
                transfer,
            } => {
                let opts = transfer.to_options();
                pool_cmds::cmd_pool_get(&pool_cmds::PoolGetParams {
                    config_path: &config_path,
                    pool_id: &pool_id,
                    pool_path: &pool_path,
                    local_dst: &local_dst,
                    overwrite: opts.overwrite,
                    buffer_size: opts.buffer_size,
                    verify_blake3: opts.verify_blake3,
                    json,
                })
                .await
            }
            PoolCommands::Duplicates => {
                pool_cmds::cmd_pool_duplicates(&config_path, cli.db.as_deref(), json).await
            }
            PoolCommands::Protection { pool_id, pool_path } => {
                pool_cmds::cmd_pool_protection(
                    &config_path,
                    cli.db.as_deref(),
                    &pool_id,
                    &pool_path,
                    json,
                )
                .await
            }
        },
        Commands::Rclone { command } => match command {
            RcloneCommands::Status { binary } => {
                Box::pin(rclone_cmds::cmd_rclone_status(binary.as_deref(), json)).await
            }
            RcloneCommands::Backends { filter, binary } => {
                Box::pin(rclone_cmds::cmd_rclone_backends(
                    binary.as_deref(),
                    filter.as_deref(),
                    json,
                ))
                .await
            }
        },
        Commands::Sync { command } => match command {
            SyncCommands::List => {
                sync_cmds::cmd_sync_list(&config_path, cli.db.as_deref(), json).await
            }
            SyncCommands::Create {
                id,
                local_root,
                remote_account,
                name,
                remote_root,
                mode,
                delete_policy,
                ignore,
                delete_guard_pct,
            } => {
                let mapped_mode = match mode {
                    SyncModeArg::OneWayBackup => drivequilt_sync::SyncMode::OneWayBackup,
                    SyncModeArg::Bidirectional => drivequilt_sync::SyncMode::Bidirectional,
                };
                let mapped_del = match delete_policy {
                    DeletePolicyArg::Preserve => drivequilt_sync::DeletePolicy::Preserve,
                    DeletePolicyArg::TrashOrArchive => {
                        drivequilt_sync::DeletePolicy::TrashOrArchive
                    }
                    DeletePolicyArg::Mirror => drivequilt_sync::DeletePolicy::Mirror,
                };
                sync_cmds::cmd_sync_create(&sync_cmds::SyncCreateParams {
                    config_path: &config_path,
                    db_override: cli.db.as_deref(),
                    id: &id,
                    name: name.as_deref(),
                    local_root: &local_root,
                    remote_account: &remote_account,
                    remote_root: &remote_root,
                    mode: mapped_mode,
                    delete_policy: mapped_del,
                    ignore_patterns: &ignore,
                    delete_guard_pct,
                    json,
                })
                .await
            }
            SyncCommands::Preview { pair_id } => {
                sync_cmds::cmd_sync_run(
                    &config_path,
                    cli.db.as_deref(),
                    &pair_id,
                    true,
                    false,
                    json,
                )
                .await
            }
            SyncCommands::Run {
                pair_id,
                allow_large_delete,
            } => {
                sync_cmds::cmd_sync_run(
                    &config_path,
                    cli.db.as_deref(),
                    &pair_id,
                    false,
                    allow_large_delete,
                    json,
                )
                .await
            }
            SyncCommands::Pause { pair_id } => {
                sync_cmds::cmd_sync_set_enabled(
                    &config_path,
                    cli.db.as_deref(),
                    &pair_id,
                    false,
                    json,
                )
                .await
            }
            SyncCommands::Resume { pair_id } => {
                sync_cmds::cmd_sync_set_enabled(
                    &config_path,
                    cli.db.as_deref(),
                    &pair_id,
                    true,
                    json,
                )
                .await
            }
            SyncCommands::History { pair_id, limit } => {
                sync_cmds::cmd_sync_history(cli.db.as_deref(), &pair_id, limit, json).await
            }
            SyncCommands::Conflicts { pair_id, all } => {
                sync_cmds::cmd_sync_conflicts(cli.db.as_deref(), &pair_id, all, json).await
            }
            SyncCommands::Resolve {
                pair_id,
                conflict_id,
                resolution,
            } => {
                let res = match resolution {
                    ConflictResArg::Local => drivequilt_sync::ConflictResolution::KeepLocal,
                    ConflictResArg::Remote => drivequilt_sync::ConflictResolution::KeepRemote,
                    ConflictResArg::Both => drivequilt_sync::ConflictResolution::KeepBoth,
                };
                sync_cmds::cmd_sync_resolve(
                    &config_path,
                    cli.db.as_deref(),
                    &pair_id,
                    &conflict_id,
                    res,
                    json,
                )
                .await
            }
            SyncCommands::Delete { pair_id } => {
                sync_cmds::cmd_sync_delete(&config_path, cli.db.as_deref(), &pair_id, json).await
            }
            SyncCommands::Schedule {
                pair_id,
                interval_secs,
                watch,
                debounce_secs,
                backend,
                keep,
                max_age_days,
                verify,
                max_retries,
            } => {
                let mapped_backend = match backend {
                    BackupBackendArg::Native => drivequilt_sync::BackupEngineBackend::Native,
                    BackupBackendArg::Rclone => drivequilt_sync::BackupEngineBackend::Rclone,
                };
                Box::pin(backup_cmds::cmd_sync_schedule(
                    &backup_cmds::ScheduleParams {
                        db_override: cli.db.as_deref(),
                        pair_id: &pair_id,
                        interval_secs,
                        watch,
                        debounce_secs,
                        backend: mapped_backend,
                        keep_versions: keep,
                        max_age_days,
                        verify_after: verify,
                        max_retries,
                        json,
                    },
                ))
                .await
            }
            SyncCommands::Unschedule { pair_id } => {
                Box::pin(backup_cmds::cmd_sync_unschedule(
                    cli.db.as_deref(),
                    &pair_id,
                    json,
                ))
                .await
            }
            SyncCommands::Schedules => {
                Box::pin(backup_cmds::cmd_sync_schedules(cli.db.as_deref(), json)).await
            }
            SyncCommands::Daemon { once, poll_secs } => {
                Box::pin(backup_cmds::cmd_sync_daemon(
                    &config_path,
                    cli.db.as_deref(),
                    once,
                    poll_secs,
                    json,
                ))
                .await
            }
            SyncCommands::Snapshots { pair_id, limit } => {
                Box::pin(backup_cmds::cmd_sync_snapshots(
                    cli.db.as_deref(),
                    &pair_id,
                    limit,
                    json,
                ))
                .await
            }
            SyncCommands::SnapshotCreate {
                pair_id,
                label,
                deep_hash,
            } => {
                Box::pin(backup_cmds::cmd_sync_snapshot_create(
                    &config_path,
                    cli.db.as_deref(),
                    &pair_id,
                    label.as_deref(),
                    deep_hash,
                    json,
                ))
                .await
            }
            SyncCommands::SnapshotVerify { snapshot_id, deep } => {
                Box::pin(backup_cmds::cmd_sync_snapshot_verify(
                    &config_path,
                    cli.db.as_deref(),
                    &snapshot_id,
                    deep,
                    json,
                ))
                .await
            }
            SyncCommands::SnapshotPrune {
                pair_id,
                keep,
                max_age_days,
            } => {
                Box::pin(backup_cmds::cmd_sync_snapshot_prune(
                    &config_path,
                    cli.db.as_deref(),
                    &pair_id,
                    keep,
                    max_age_days,
                    json,
                ))
                .await
            }
            SyncCommands::Restore {
                snapshot_id,
                to,
                path,
                conflict,
                dry_run,
                no_verify,
            } => {
                let conflict_mode = match conflict {
                    RestoreConflictArg::Rename => drivequilt_sync::RestoreConflictMode::Rename,
                    RestoreConflictArg::Skip => drivequilt_sync::RestoreConflictMode::Skip,
                    RestoreConflictArg::Overwrite => {
                        drivequilt_sync::RestoreConflictMode::Overwrite
                    }
                };
                Box::pin(backup_cmds::cmd_sync_restore(&backup_cmds::RestoreParams {
                    config_path: &config_path,
                    db_override: cli.db.as_deref(),
                    snapshot_id: &snapshot_id,
                    target_dir: &to,
                    path_filter: path.as_deref(),
                    conflict_mode,
                    dry_run,
                    no_verify,
                    json,
                }))
                .await
            }
            SyncCommands::Restores { pair_id, limit } => {
                Box::pin(backup_cmds::cmd_sync_restores(
                    cli.db.as_deref(),
                    &pair_id,
                    limit,
                    json,
                ))
                .await
            }
        },
        Commands::Vault { command } => match command {
            VaultCommands::Init {
                vault_dir,
                passphrase_env,
            } => vault_cmds::cmd_vault_init(&vault_dir, passphrase_env.as_deref(), json),
            VaultCommands::Status { vault_dir } => vault_cmds::cmd_vault_status(&vault_dir, json),
            VaultCommands::List { vault_dir } => vault_cmds::cmd_vault_list(&vault_dir, json),
            VaultCommands::Encrypt {
                vault_dir,
                input_file,
                name,
                passphrase_env,
            } => vault_cmds::cmd_vault_encrypt(
                &vault_dir,
                &input_file,
                name.as_deref(),
                passphrase_env.as_deref(),
                json,
            ),
            VaultCommands::Decrypt {
                vault_dir,
                encrypted,
                output_file,
                passphrase_env,
                recovery_key_env,
            } => vault_cmds::cmd_vault_decrypt(
                &vault_dir,
                &encrypted,
                &output_file,
                passphrase_env.as_deref(),
                recovery_key_env.as_deref(),
                json,
            ),
            VaultCommands::Verify {
                vault_dir,
                encrypted,
                passphrase_env,
            } => vault_cmds::cmd_vault_verify(
                &vault_dir,
                &encrypted,
                passphrase_env.as_deref(),
                json,
            ),
            VaultCommands::RotatePassphrase {
                vault_dir,
                old_passphrase_env,
                new_passphrase_env,
            } => vault_cmds::cmd_vault_rotate_passphrase(
                &vault_dir,
                old_passphrase_env.as_deref(),
                new_passphrase_env.as_deref(),
                json,
            ),
            VaultCommands::Recover {
                vault_dir,
                encrypted,
                output_file,
                recovery_key_env,
            } => vault_cmds::cmd_vault_decrypt(
                &vault_dir,
                &encrypted,
                &output_file,
                None,
                Some(&recovery_key_env),
                json,
            ),
        },
        Commands::Stream {
            path,
            open,
            timeout_secs,
        } => stream_cmds::cmd_stream(&config_path, &path, open, timeout_secs, json).await,
        Commands::Index {
            path,
            mode,
            batch_size,
            no_prune,
        } => {
            let mapped = match mode {
                IndexModeArg::Shallow => drivequilt_metadata::IndexMode::Shallow,
                IndexModeArg::Content => drivequilt_metadata::IndexMode::Content,
            };
            metadata_cmds::cmd_index(
                &config_path,
                cli.db.as_deref(),
                path.as_deref(),
                mapped,
                batch_size,
                no_prune,
                json,
            )
            .await
        }
        Commands::Search {
            query,
            limit,
            offset,
        } => metadata_cmds::cmd_search(cli.db.as_deref(), &query, limit, offset, json).await,
        Commands::Stats => metadata_cmds::cmd_stats(cli.db.as_deref(), json).await,
        Commands::Copies {
            path,
            entry_id,
            verify,
        } => {
            metadata_cmds::cmd_copies(
                &config_path,
                cli.db.as_deref(),
                path.as_deref(),
                entry_id,
                verify,
                json,
            )
            .await
        }
        Commands::ManageCopies {
            path,
            entry_id,
            destinations,
            apply,
        } => {
            Box::pin(copy_cmds::cmd_manage_copies(
                &config_path,
                cli.db.as_deref(),
                path.as_deref(),
                entry_id,
                &destinations,
                apply,
                json,
            ))
            .await
        }
        Commands::Ls { path } => cmd_ls(&config_path, &path, json).await,
        Commands::Stat { path } => cmd_stat(&config_path, &path, json).await,
        Commands::Mkdir { path } => cmd_mkdir(&config_path, &path, json).await,
        Commands::Upload {
            local_src,
            virtual_dst,
            transfer,
        } => {
            cmd_upload(
                &config_path,
                &local_src,
                &virtual_dst,
                &transfer,
                json,
                &cancel,
            )
            .await
        }
        Commands::Download {
            virtual_src,
            local_dst,
            transfer,
        } => {
            cmd_download(
                &config_path,
                &virtual_src,
                &local_dst,
                &transfer,
                json,
                &cancel,
            )
            .await
        }
        Commands::Copy { src, dst, transfer } => {
            cmd_copy(&config_path, &src, &dst, &transfer, json, &cancel).await
        }
        Commands::Move {
            src,
            dst,
            overwrite,
            skip,
            buffer_size,
        } => {
            transfer_cmds::cmd_move(
                &transfer_cmds::MoveParams {
                    config_path: &config_path,
                    db_override: cli.db.as_deref(),
                    src: &src,
                    dst: &dst,
                    overwrite: overwrite_from_flags(overwrite, skip),
                    buffer_size,
                    json,
                },
                &cancel,
            )
            .await
        }
        Commands::Transfer { command } => {
            cmd_transfer(&config_path, cli.db.as_deref(), command, json, &cancel).await
        }
        Commands::Rename {
            src,
            dst,
            overwrite,
            skip,
        } => cmd_rename(&config_path, &src, &dst, overwrite, skip, json).await,
        Commands::Delete { path, dir, yes } => {
            cmd_delete(&config_path, &path, dir, yes, json).await
        }
        Commands::Doctor => cmd_doctor(&config_path, json).await,
    }
}

async fn cmd_transfer(
    config_path: &std::path::Path,
    db_override: Option<&std::path::Path>,
    command: TransferCommands,
    json: bool,
    cancel: &CancellationToken,
) -> DriveQuiltResult<()> {
    use drivequilt_metadata::{TransferJobState, TransferOpKind};
    match command {
        TransferCommands::List { state, limit } => {
            transfer_cmds::cmd_transfer_list(
                db_override,
                state.map(TransferStateArg::to_db),
                limit,
                json,
            )
            .await
        }
        TransferCommands::Enqueue {
            op,
            src,
            dst,
            overwrite,
            skip,
        } => {
            let kind = match op {
                TransferOpArg::Copy => TransferOpKind::Copy,
                TransferOpArg::Move => TransferOpKind::Move,
            };
            transfer_cmds::cmd_transfer_enqueue(
                config_path,
                db_override,
                kind,
                &src,
                &dst,
                overwrite_from_flags(overwrite, skip),
                json,
            )
            .await
        }
        TransferCommands::Run {
            concurrency,
            per_provider,
            max_retries,
            buffer_size,
        } => {
            transfer_cmds::cmd_transfer_run(
                &transfer_cmds::TransferRunParams {
                    config_path,
                    db_override,
                    concurrency,
                    per_provider,
                    max_retries,
                    buffer_size,
                    json,
                },
                cancel,
            )
            .await
        }
        TransferCommands::Pause { id } => {
            transfer_cmds::cmd_transfer_control(
                db_override,
                &id,
                TransferJobState::Paused,
                "pause",
                json,
            )
            .await
        }
        TransferCommands::Resume { id } => {
            transfer_cmds::cmd_transfer_control(
                db_override,
                &id,
                TransferJobState::Queued,
                "resume",
                json,
            )
            .await
        }
        TransferCommands::Cancel { id } => {
            transfer_cmds::cmd_transfer_control(
                db_override,
                &id,
                TransferJobState::Cancelled,
                "cancel",
                json,
            )
            .await
        }
        TransferCommands::Retry { id } => {
            transfer_cmds::cmd_transfer_control(
                db_override,
                &id,
                TransferJobState::Queued,
                "retry",
                json,
            )
            .await
        }
        TransferCommands::Clear => transfer_cmds::cmd_transfer_clear(db_override, json).await,
    }
}

fn cmd_version(json: bool) -> DriveQuiltResult<()> {
    let info = VersionOutput {
        name: "drivequilt",
        version: env!("CARGO_PKG_VERSION"),
        edition: "2024",
        target: "phase-4-persistent-transfers",
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    };
    if json {
        write_json(&info)
    } else {
        write_stdout(&format!(
            "{} {} (Rust {}, {}/{})",
            info.name, info.version, info.edition, info.os, info.arch
        ));
        Ok(())
    }
}

#[allow(clippy::too_many_lines)]
async fn cmd_provider(
    config_path: &std::path::Path,
    command: ProviderCommands,
    json: bool,
) -> DriveQuiltResult<()> {
    match command {
        ProviderCommands::AddLocal { id, path, name } => {
            let pid = ProviderId::new(&id)?;
            let display_name = name.unwrap_or_else(|| pid.to_string());
            let provider = LocalFsProvider::new(pid.clone(), &display_name, &path)?;
            let canonical = provider.canonical_root().to_path_buf();

            let mut cfg = DriveQuiltConfig::load_from(config_path)?;
            cfg.add_local(LocalProviderConfig {
                id: pid.clone(),
                name: display_name.clone(),
                root_path: canonical.clone(),
            })?;
            cfg.save_to(config_path)?;

            if json {
                write_json(&provider.descriptor())
            } else {
                write_stdout(&format!(
                    "Registered provider '{}' ({}) -> {}",
                    pid,
                    display_name,
                    canonical.display()
                ));
                Ok(())
            }
        }
        ProviderCommands::AddGdrive {
            id,
            name,
            scope,
            drive_id,
            client_name,
        } => {
            let mapped = match scope {
                DriveScopeArg::DriveFile => GoogleDriveScope::DriveFile,
                DriveScopeArg::Drive => GoogleDriveScope::DriveFull,
            };
            cmd_add_gdrive(config_path, &id, name, mapped, drive_id, &client_name, json)
        }
        ProviderCommands::AddWebdav {
            id,
            endpoint,
            username,
            name,
            root,
            allow_insecure_http,
            alpha_cloud,
        } => cmd_add_webdav(
            config_path,
            &cloud_cmds::AddWebdavParams {
                id: &id,
                endpoint: &endpoint,
                username: &username,
                name,
                root: &root,
                allow_insecure_http,
                is_alpha_cloud: alpha_cloud,
            },
            json,
        ),
        ProviderCommands::AddS3 {
            id,
            bucket,
            region,
            access_key_id,
            endpoint,
            root,
            flavor,
            path_style,
            allow_insecure_http,
            name,
        } => {
            let mapped = match flavor.to_ascii_lowercase().as_str() {
                "s3" => drivequilt_storage::S3CompatFlavor::S3,
                "r2" | "cloudflare_r2" | "cloudflare-r2" => {
                    drivequilt_storage::S3CompatFlavor::CloudflareR2
                }
                "b2" | "backblaze_b2" | "backblaze-b2" => {
                    drivequilt_storage::S3CompatFlavor::BackblazeB2
                }
                other => {
                    return Err(DriveQuiltError::InvalidConfig {
                        reason: format!("unknown S3 flavor '{other}' (expected s3, r2, or b2)"),
                    });
                }
            };
            cloud_cmds::cmd_add_s3(
                config_path,
                &cloud_cmds::AddS3Params {
                    id: &id,
                    flavor: mapped,
                    bucket: &bucket,
                    region: &region,
                    endpoint,
                    root: &root,
                    access_key_id: &access_key_id,
                    path_style,
                    allow_insecure_http,
                    name,
                },
                json,
            )
        }
        ProviderCommands::AddSftp {
            id,
            host,
            port,
            username,
            root,
            key_path,
            name,
            insecure_skip_host_key,
        } => cloud_cmds::cmd_add_sftp(
            config_path,
            &id,
            &host,
            port,
            &username,
            &root,
            key_path,
            name,
            !insecure_skip_host_key,
            json,
        ),
        ProviderCommands::AddHttp {
            id,
            endpoint,
            root,
            name,
            with_token,
            allow_insecure_http,
        } => cloud_cmds::cmd_add_http(
            config_path,
            &id,
            &endpoint,
            &root,
            name,
            with_token,
            allow_insecure_http,
            json,
        ),
        ProviderCommands::AddFtp {
            id,
            host,
            port,
            username,
            root,
            name,
            allow_insecure_plaintext,
        } => cloud_cmds::cmd_add_ftp(
            config_path,
            &id,
            &host,
            port,
            &username,
            &root,
            name,
            allow_insecure_plaintext,
            json,
        ),
        ProviderCommands::AddRclone {
            id,
            backend,
            root,
            name,
            options,
            secret_keys,
            no_obscure,
            rclone_binary,
        } => rclone_cmds::cmd_add_rclone(&rclone_cmds::AddRcloneParams {
            config_path,
            id: &id,
            backend: &backend,
            root: &root,
            name: name.as_deref(),
            options: &options,
            secret_keys: &secret_keys,
            no_obscure,
            rclone_binary,
            json,
        }),
        ProviderCommands::Login { id } | ProviderCommands::Reconnect { id } => {
            cmd_provider_login(config_path, &id, json).await
        }
        ProviderCommands::Logout { id } => cmd_provider_logout(config_path, &id, json).await,
        ProviderCommands::Quota { id } => cmd_provider_quota(config_path, &id, json).await,
        ProviderCommands::Health { id } => {
            cmd_provider_health(config_path, id.as_deref(), json).await
        }
        ProviderCommands::List => cmd_provider_list(config_path, json).await,
        ProviderCommands::Remove { id } => {
            let pid = ProviderId::new(&id)?;
            let mut cfg = DriveQuiltConfig::load_from(config_path)?;
            let removed_cred = cfg.remove_any(&pid)?;
            cfg.save_to(config_path)?;
            if let Some(cred_id) = removed_cred {
                let store: Arc<dyn CredentialStore> = Arc::new(OsKeyringStore::default());
                if let Err(err) = store.delete(&cred_id) {
                    return Err(DriveQuiltError::Internal(format!(
                        "removed provider '{pid}' from config, but failed to delete OS keyring credential: {err}"
                    )));
                }
            }
            if json {
                write_json(&serde_json::json!({ "removed": pid.as_str() }))
            } else {
                write_stdout(&format!(
                    "Removed provider '{pid}' from configuration (files on disk/cloud were untouched)."
                ));
                Ok(())
            }
        }
        ProviderCommands::Info { id } => cmd_provider_info(config_path, &id, json).await,
    }
}

async fn cmd_provider_list(config_path: &std::path::Path, json: bool) -> DriveQuiltResult<()> {
    let (_cfg, registry, mut unavailable) = load_ctx(config_path)?;
    let mut items = Vec::new();
    for desc in registry.descriptors()? {
        let health = registry.get(&desc.id)?.health().await;
        items.push(ProviderListItem {
            id: desc.id.to_string(),
            display_name: desc.display_name,
            kind: desc.kind.to_string(),
            location: desc.location,
            health,
        });
    }
    items.append(&mut unavailable);
    items.sort_by(|a, b| a.id.cmp(&b.id));

    if json {
        write_json(&items)
    } else if items.is_empty() {
        write_stdout(
            "No providers configured. Add one with: drivequilt provider add-local <id> <path>",
        );
        Ok(())
    } else {
        for item in items {
            write_stdout(&format!(
                "{:<16} {:<12} {:<12?} {}",
                item.id, item.kind, item.health, item.location
            ));
        }
        Ok(())
    }
}

async fn cmd_provider_info(
    config_path: &std::path::Path,
    id: &str,
    json: bool,
) -> DriveQuiltResult<()> {
    let pid = ProviderId::new(id)?;
    let (_cfg, registry, _) = load_ctx(config_path)?;
    let provider = registry.get(&pid)?;
    let desc = provider.descriptor();
    let health = provider.health().await;
    let quota = provider.quota().await?;
    if json {
        #[derive(Serialize)]
        struct InfoOut {
            descriptor: drivequilt_core::ProviderDescriptor,
            health: drivequilt_core::ProviderHealth,
            quota: drivequilt_core::QuotaInfo,
        }
        write_json(&InfoOut {
            descriptor: desc,
            health,
            quota,
        })
    } else {
        write_stdout(&format!("ID:           {}", desc.id));
        write_stdout(&format!("Name:         {}", desc.display_name));
        write_stdout(&format!("Kind:         {}", desc.kind));
        write_stdout(&format!("Location:     {}", desc.location));
        write_stdout(&format!("Health:       {health:?}"));
        write_stdout(&format!(
            "Capabilities: read={} write={} list={} stat={} mkdir={} delete={} copy={} rename={} range={} quota={} stable_ids={}",
            desc.capabilities.read,
            desc.capabilities.write,
            desc.capabilities.list,
            desc.capabilities.stat,
            desc.capabilities.create_dir,
            desc.capabilities.delete,
            desc.capabilities.copy,
            desc.capabilities.rename,
            desc.capabilities.range_read,
            desc.capabilities.quota_reporting,
            desc.capabilities.stable_file_ids
        ));
        Ok(())
    }
}

async fn cmd_ls(config_path: &std::path::Path, path: &str, json: bool) -> DriveQuiltResult<()> {
    let vp = VirtualPath::parse(path)?;
    let (_cfg, registry, _) = load_ctx(config_path)?;
    if vp.is_root() {
        let descriptors = registry.descriptors()?;
        if json {
            write_json(&descriptors)
        } else if descriptors.is_empty() {
            write_stdout("Namespace root '/' is empty (no providers configured).");
            Ok(())
        } else {
            for d in descriptors {
                write_stdout(&format!("dir   /{}/  ({})", d.id, d.display_name));
            }
            Ok(())
        }
    } else {
        let (provider, rel_path) = registry.resolve(&vp)?;
        let entries = provider.list(&rel_path).await?;
        if json {
            write_json(&entries)
        } else {
            for e in entries {
                let kind = match e.kind {
                    EntryKind::Directory => "dir",
                    EntryKind::File => "file",
                    EntryKind::VirtualDocument => "vdoc",
                    EntryKind::Symlink => "link",
                };
                let size = e
                    .size_bytes
                    .map_or_else(|| "-".to_owned(), |s| s.to_string());
                write_stdout(&format!("{kind:<5} {size:>12}  {}", e.name));
            }
            Ok(())
        }
    }
}

async fn cmd_stat(config_path: &std::path::Path, path: &str, json: bool) -> DriveQuiltResult<()> {
    let vp = VirtualPath::parse(path)?;
    let (_cfg, registry, _) = load_ctx(config_path)?;
    let (provider, rel_path) = registry.resolve(&vp)?;
    let meta = provider.stat(&rel_path).await?;
    if json {
        write_json(&meta)
    } else {
        write_stdout(&format!("Path:     {vp}"));
        write_stdout(&format!("Name:     {}", meta.name));
        write_stdout(&format!("Kind:     {:?}", meta.kind));
        write_stdout(&format!(
            "Size:     {}",
            meta.size_bytes
                .map_or_else(|| "-".to_owned(), |s| format!("{s} bytes"))
        ));
        if let Some(fid) = &meta.file_id {
            write_stdout(&format!("File ID:  {fid}"));
        }
        if let Some(ts) = meta.modified_at {
            write_stdout(&format!("Modified: {ts}"));
        }
        Ok(())
    }
}

async fn cmd_mkdir(config_path: &std::path::Path, path: &str, json: bool) -> DriveQuiltResult<()> {
    let vp = VirtualPath::parse(path)?;
    let (_cfg, registry, _) = load_ctx(config_path)?;
    let (provider, rel_path) = registry.resolve(&vp)?;
    provider.create_dir(&rel_path).await?;
    if json {
        write_json(&serde_json::json!({ "created": vp.as_str() }))
    } else {
        write_stdout(&format!("Created directory {vp}"));
        Ok(())
    }
}

async fn cmd_upload(
    config_path: &std::path::Path,
    local_src: &std::path::Path,
    virtual_dst: &str,
    transfer: &TransferFlags,
    json: bool,
    cancel: &CancellationToken,
) -> DriveQuiltResult<()> {
    let dst_vp = VirtualPath::parse(virtual_dst)?;
    let (_cfg, registry, _) = load_ctx(config_path)?;
    let (dst_provider, dst_rel) = registry.resolve(&dst_vp)?;
    let opts = transfer.to_options();
    let cb = make_progress_cb(!json);
    let summary = upload_local_file(
        local_src,
        TransferEndpoint {
            provider: dst_provider.as_ref(),
            path: &dst_rel,
            label: &dst_vp,
        },
        &opts,
        cancel,
        cb.as_ref(),
    )
    .await?;
    if !json && cb.is_some() {
        let _ = writeln!(std::io::stderr());
    }
    if json {
        write_json(&summary)
    } else if summary.skipped {
        write_stdout(&format!("Skipped existing destination {dst_vp}"));
        Ok(())
    } else {
        write_stdout(&format!(
            "Uploaded {} bytes -> {dst_vp}",
            summary.bytes_transferred
        ));
        Ok(())
    }
}

async fn cmd_download(
    config_path: &std::path::Path,
    virtual_src: &str,
    local_dst: &std::path::Path,
    transfer: &TransferFlags,
    json: bool,
    cancel: &CancellationToken,
) -> DriveQuiltResult<()> {
    let src_vp = VirtualPath::parse(virtual_src)?;
    let (_cfg, registry, _) = load_ctx(config_path)?;
    let (src_provider, src_rel) = registry.resolve(&src_vp)?;
    let opts = transfer.to_options();
    let cb = make_progress_cb(!json);
    let summary = download_to_local_file(
        TransferEndpoint {
            provider: src_provider.as_ref(),
            path: &src_rel,
            label: &src_vp,
        },
        local_dst,
        &opts,
        cancel,
        cb.as_ref(),
    )
    .await?;
    if !json && cb.is_some() {
        let _ = writeln!(std::io::stderr());
    }
    if json {
        write_json(&summary)
    } else if summary.skipped {
        write_stdout(&format!(
            "Skipped existing destination {}",
            local_dst.display()
        ));
        Ok(())
    } else {
        write_stdout(&format!(
            "Downloaded {} bytes -> {}",
            summary.bytes_transferred,
            local_dst.display()
        ));
        Ok(())
    }
}

async fn cmd_copy(
    config_path: &std::path::Path,
    src: &str,
    dst: &str,
    transfer: &TransferFlags,
    json: bool,
    cancel: &CancellationToken,
) -> DriveQuiltResult<()> {
    let src_vp = VirtualPath::parse(src)?;
    let dst_vp = VirtualPath::parse(dst)?;
    let (_cfg, registry, _) = load_ctx(config_path)?;
    let (src_provider, src_rel) = registry.resolve(&src_vp)?;
    let (dst_provider, dst_rel) = registry.resolve(&dst_vp)?;
    let opts = transfer.to_options();
    let cb = make_progress_cb(!json);
    let summary = copy_between_providers(
        TransferEndpoint {
            provider: src_provider.as_ref(),
            path: &src_rel,
            label: &src_vp,
        },
        TransferEndpoint {
            provider: dst_provider.as_ref(),
            path: &dst_rel,
            label: &dst_vp,
        },
        &opts,
        cancel,
        cb.as_ref(),
    )
    .await?;
    if !json && cb.is_some() {
        let _ = writeln!(std::io::stderr());
    }
    if json {
        write_json(&summary)
    } else if summary.skipped {
        write_stdout(&format!("Skipped existing destination {dst_vp}"));
        Ok(())
    } else {
        write_stdout(&format!(
            "Copied {} bytes: {src_vp} -> {dst_vp}",
            summary.bytes_transferred
        ));
        Ok(())
    }
}

async fn cmd_rename(
    config_path: &std::path::Path,
    src: &str,
    dst: &str,
    overwrite: bool,
    skip: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let src_vp = VirtualPath::parse(src)?;
    let dst_vp = VirtualPath::parse(dst)?;
    let (src_id, src_rel): (ProviderId, ProviderPath) =
        src_vp
            .resolve()?
            .ok_or_else(|| DriveQuiltError::InvalidVirtualPath {
                path: src_vp.to_string(),
                reason: "cannot rename namespace root".to_owned(),
            })?;
    let (dst_id, dst_rel): (ProviderId, ProviderPath) =
        dst_vp
            .resolve()?
            .ok_or_else(|| DriveQuiltError::InvalidVirtualPath {
                path: dst_vp.to_string(),
                reason: "cannot rename to namespace root".to_owned(),
            })?;
    if src_id != dst_id {
        return Err(DriveQuiltError::UnsupportedOperation {
            provider: src_id.to_string(),
            operation: "cross-provider rename/move is deferred until Phase 4 durable journal; use 'copy' then verified 'delete'".to_owned(),
        });
    }
    let (_cfg, registry, _) = load_ctx(config_path)?;
    registry
        .get(&src_id)?
        .rename(&src_rel, &dst_rel, overwrite_from_flags(overwrite, skip))
        .await?;
    if json {
        write_json(&serde_json::json!({ "from": src_vp.as_str(), "to": dst_vp.as_str() }))
    } else {
        write_stdout(&format!("Renamed {src_vp} -> {dst_vp}"));
        Ok(())
    }
}

async fn cmd_delete(
    config_path: &std::path::Path,
    path: &str,
    dir: bool,
    yes: bool,
    json: bool,
) -> DriveQuiltResult<()> {
    let vp = VirtualPath::parse(path)?;
    if !yes {
        return Err(DriveQuiltError::ConfirmationRequired {
            action: format!(
                "re-run with --yes to delete {}{}",
                if dir { "empty directory " } else { "file " },
                vp
            ),
        });
    }
    let (_cfg, registry, _) = load_ctx(config_path)?;
    let (provider, rel_path) = registry.resolve(&vp)?;
    if dir {
        provider.delete_empty_dir(&rel_path).await?;
    } else {
        provider.delete_file(&rel_path).await?;
    }
    if json {
        write_json(&serde_json::json!({ "deleted": vp.as_str(), "dir": dir }))
    } else {
        write_stdout(&format!("Deleted {vp}"));
        Ok(())
    }
}

async fn cmd_doctor(config_path: &std::path::Path, json: bool) -> DriveQuiltResult<()> {
    let config_exists = config_path.exists();
    let (cfg, registry, mut unavailable) = load_ctx(config_path)?;
    let mut items = Vec::new();
    let mut healthy_count = 0usize;
    for desc in registry.descriptors()? {
        let health = registry.get(&desc.id)?.health().await;
        if health == drivequilt_core::ProviderHealth::Online {
            healthy_count += 1;
        }
        items.push(ProviderListItem {
            id: desc.id.to_string(),
            display_name: desc.display_name,
            kind: desc.kind.to_string(),
            location: desc.location,
            health,
        });
    }
    let unhealthy_count = unavailable.len()
        + items
            .iter()
            .filter(|i| i.health != drivequilt_core::ProviderHealth::Online)
            .count();
    items.append(&mut unavailable);
    items.sort_by(|a, b| a.id.cmp(&b.id));

    let report = DoctorReport {
        config_path: config_path.display().to_string(),
        config_exists,
        schema_version: cfg.schema_version,
        provider_count: items.len(),
        healthy_count,
        unhealthy_count,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        providers: items,
    };

    if json {
        write_json(&report)
    } else {
        write_stdout("DriveQuilt Doctor");
        write_stdout(&format!(
            "  Config:    {} ({})",
            report.config_path,
            if report.config_exists {
                "present"
            } else {
                "not yet created"
            }
        ));
        write_stdout(&format!("  Platform:  {}/{}", report.os, report.arch));
        write_stdout(&format!(
            "  Providers: {} total ({} healthy, {} unhealthy)",
            report.provider_count, report.healthy_count, report.unhealthy_count
        ));
        for p in &report.providers {
            write_stdout(&format!("    - {} ({}): {:?}", p.id, p.kind, p.health));
        }
        Ok(())
    }
}

fn main() -> ExitCode {
    // Windows defaults to a 1 MiB main-thread stack; debug builds of Clap's
    // generated subcommand tree and async entry frames can exceed 1 MiB.
    let builder = std::thread::Builder::new()
        .name("drivequilt-cli".to_owned())
        .stack_size(8 * 1024 * 1024);
    let handle = match builder.spawn(run_main) {
        Ok(h) => h,
        Err(err) => {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "error: failed to launch CLI runtime: {err}");
            return ExitCode::FAILURE;
        }
    };
    handle.join().unwrap_or(ExitCode::FAILURE)
}

fn run_main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(8 * 1024 * 1024)
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "error: failed to initialize async runtime: {err}");
            return ExitCode::FAILURE;
        }
    };

    // Keep the command workflow on the heap for bounded stack frames.
    match rt.block_on(Box::pin(run_command(cli))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::debug!(error = %err, "command failed");
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "error: {err}");
            ExitCode::from(err.exit_code())
        }
    }
}

#[cfg(test)]
mod dispatcher_tests {
    use super::*;

    fn future_size<F: std::future::Future>(_factory: impl FnOnce() -> F) -> usize {
        std::mem::size_of::<F>()
    }

    #[test]
    fn command_dispatch_future_stays_bounded() {
        let cli = Cli::try_parse_from(["drivequilt", "version"]).expect("parse version");
        let bytes = future_size(|| run_command(cli));
        assert!(
            bytes <= 128 * 1024,
            "command dispatch future is {bytes} bytes; use heap boundaries for large command workflows"
        );
    }
}
