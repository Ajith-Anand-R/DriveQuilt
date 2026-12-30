//! Alpha Nexus CLI (`alpha-nexus`) — Phase 1 core storage engine interface.
//!
//! Structured logs are written exclusively to `stderr`. Command results and `--json`
//! payloads are written cleanly to `stdout`.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Args, Parser, Subcommand};
use nexus_core::{
    DEFAULT_BUFFER_SIZE, EntryKind, NexusError, NexusResult, OverwritePolicy, ProviderId,
    ProviderPath, TransferOptions, VirtualPath,
};
use nexus_storage::{
    LocalFsProvider, LocalProviderConfig, NexusConfig, ProgressCallback, StorageProvider,
    StorageRegistry, copy_between_providers, default_config_path, download_to_local_file,
    upload_local_file,
};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

/// Alpha Nexus — One App. All Your Storage.
#[derive(Debug, Parser)]
#[command(
    name = "alpha-nexus",
    version,
    about = "One App. All Your Storage. (Phase 1 core storage engine CLI)",
    after_help = "Examples:\n  alpha-nexus provider add-local documents \"D:/Documents\"\n  alpha-nexus provider list\n  alpha-nexus ls /documents/\n  alpha-nexus copy /documents/report.pdf /backup/report.pdf\n  alpha-nexus doctor"
)]
struct Cli {
    /// Override configuration file path (defaults to OS config directory or ALPHA_NEXUS_CONFIG).
    #[arg(long, global = true)]
    config: Option<PathBuf>,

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

    /// Manage connected storage providers.
    Provider {
        #[command(subcommand)]
        command: ProviderCommands,
    },

    /// List namespace root or entries inside a virtual directory.
    Ls {
        /// Virtual path (e.g., `/` or `/documents/`).
        #[arg(default_value = "/")]
        path: String,
    },

    /// Retrieve metadata for a virtual file or directory.
    Stat {
        /// Virtual path (e.g., `/documents/report.pdf`).
        path: String,
    },

    /// Create a directory inside a registered provider.
    Mkdir {
        /// Virtual directory path (e.g., `/documents/2026`).
        path: String,
    },

    /// Upload a local OS file into a registered provider.
    Upload {
        /// Local source file path.
        local_src: PathBuf,
        /// Destination virtual path (e.g., `/documents/report.pdf`).
        virtual_dst: String,
        #[command(flatten)]
        transfer: TransferFlags,
    },

    /// Download a file from a registered provider to a local OS path.
    Download {
        /// Source virtual path (e.g., `/documents/report.pdf`).
        virtual_src: String,
        /// Local destination file path.
        local_dst: PathBuf,
        #[command(flatten)]
        transfer: TransferFlags,
    },

    /// Copy a file between providers or within the same provider.
    Copy {
        /// Source virtual path.
        src: String,
        /// Destination virtual path.
        dst: String,
        #[command(flatten)]
        transfer: TransferFlags,
    },

    /// Rename or move a file within the same provider.
    Rename {
        /// Source virtual path.
        src: String,
        /// Destination virtual path (must belong to the same provider).
        dst: String,
        /// Overwrite destination if it already exists.
        #[arg(long)]
        overwrite: bool,
        /// Skip if destination already exists.
        #[arg(long, conflicts_with = "overwrite")]
        skip: bool,
    },

    /// Delete a file or empty directory (requires --yes confirmation).
    Delete {
        /// Target virtual path.
        path: String,
        /// Delete an empty directory instead of a file.
        #[arg(long)]
        dir: bool,
        /// Confirm destructive deletion.
        #[arg(long)]
        yes: bool,
    },

    /// Inspect configuration, provider health, and runtime environment.
    Doctor,
}

#[derive(Debug, Subcommand)]
enum ProviderCommands {
    /// Register a local filesystem root as a storage provider.
    AddLocal {
        /// Stable slug identifier (lowercase ASCII, digits, '-' or '_').
        id: String,
        /// Existing local directory path to expose as the provider root.
        path: PathBuf,
        /// Optional human-readable display name (defaults to id).
        #[arg(long)]
        name: Option<String>,
    },

    /// List all configured storage providers and their health status.
    List,

    /// Unregister a configured storage provider (never deletes user files).
    Remove {
        /// Provider identifier to remove.
        id: String,
    },

    /// Display detailed capabilities, location, health, and quota info for a provider.
    Info {
        /// Provider identifier.
        id: String,
    },
}

#[derive(Debug, Args)]
struct TransferFlags {
    /// Replace destination if it already exists.
    #[arg(long)]
    overwrite: bool,
    /// Skip transfer if destination already exists.
    #[arg(long, conflicts_with = "overwrite")]
    skip: bool,
    /// Bounded streaming buffer size in bytes (4 KiB..16 MiB).
    #[arg(long, default_value_t = DEFAULT_BUFFER_SIZE)]
    buffer_size: usize,
    /// Disable post-transfer BLAKE3 verification.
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
struct ProviderListItem {
    id: String,
    display_name: String,
    kind: String,
    location: String,
    health: nexus_core::ProviderHealth,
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

fn write_stdout(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}");
}

fn write_json<T: Serialize>(value: &T) -> NexusResult<()> {
    let rendered = serde_json::to_string_pretty(value)
        .map_err(|err| NexusError::Internal(format!("json serialization failed: {err}")))?;
    write_stdout(&rendered);
    Ok(())
}

fn make_progress_cb(enabled: bool) -> Option<ProgressCallback> {
    if !enabled {
        return None;
    }
    Some(Arc::new(|p: nexus_core::TransferProgress| {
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

fn load_registry(config: &NexusConfig) -> (StorageRegistry, Vec<ProviderListItem>) {
    let registry = StorageRegistry::new();
    let mut statuses = Vec::new();
    for entry in &config.local_providers {
        match LocalFsProvider::new(entry.id.clone(), entry.name.clone(), &entry.root_path) {
            Ok(provider) => {
                let arc: Arc<dyn StorageProvider> = Arc::new(provider);
                if let Err(err) = registry.register(arc) {
                    statuses.push(ProviderListItem {
                        id: entry.id.to_string(),
                        display_name: entry.name.clone(),
                        kind: "local_fs".to_owned(),
                        location: entry.root_path.display().to_string(),
                        health: nexus_core::ProviderHealth::Unavailable {
                            reason: err.to_string(),
                        },
                    });
                }
            }
            Err(err) => {
                statuses.push(ProviderListItem {
                    id: entry.id.to_string(),
                    display_name: entry.name.clone(),
                    kind: "local_fs".to_owned(),
                    location: entry.root_path.display().to_string(),
                    health: nexus_core::ProviderHealth::Unavailable {
                        reason: err.to_string(),
                    },
                });
            }
        }
    }
    (registry, statuses)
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

async fn run_command(cli: Cli) -> NexusResult<()> {
    let config_path = match cli.config {
        Some(p) => p,
        None => default_config_path()?,
    };
    let cancel = CancellationToken::new();

    match cli.command {
        Commands::Version => {
            let info = VersionOutput {
                name: "alpha-nexus",
                version: env!("CARGO_PKG_VERSION"),
                edition: "2024",
                target: "phase-1-core-storage",
                os: std::env::consts::OS,
                arch: std::env::consts::ARCH,
            };
            if cli.json {
                write_json(&info)?;
            } else {
                write_stdout(&format!(
                    "{} {} (Rust {}, {}/{})",
                    info.name, info.version, info.edition, info.os, info.arch
                ));
            }
        }

        Commands::Provider { command } => match command {
            ProviderCommands::AddLocal { id, path, name } => {
                let pid = ProviderId::new(&id)?;
                let display_name = name.unwrap_or_else(|| pid.to_string());
                // Validate directory is accessible before saving configuration.
                let provider = LocalFsProvider::new(pid.clone(), &display_name, &path)?;
                let canonical = provider.canonical_root().to_path_buf();

                let mut cfg = NexusConfig::load_from(&config_path)?;
                cfg.add_local(LocalProviderConfig {
                    id: pid.clone(),
                    name: display_name.clone(),
                    root_path: canonical.clone(),
                })?;
                cfg.save_to(&config_path)?;

                if cli.json {
                    write_json(&provider.descriptor())?;
                } else {
                    write_stdout(&format!(
                        "Registered provider '{}' ({}) -> {}",
                        pid,
                        display_name,
                        canonical.display()
                    ));
                }
            }

            ProviderCommands::List => {
                let cfg = NexusConfig::load_from(&config_path)?;
                let (registry, mut unavailable) = load_registry(&cfg);
                let mut items = Vec::new();
                for desc in registry.descriptors()? {
                    let provider = registry.get(&desc.id)?;
                    let health = provider.health().await;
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

                if cli.json {
                    write_json(&items)?;
                } else if items.is_empty() {
                    write_stdout(
                        "No providers configured. Add one with: alpha-nexus provider add-local <id> <path>",
                    );
                } else {
                    for item in items {
                        write_stdout(&format!(
                            "{:<16} {:<10} {:<12?} {}",
                            item.id, item.kind, item.health, item.location
                        ));
                    }
                }
            }

            ProviderCommands::Remove { id } => {
                let pid = ProviderId::new(&id)?;
                let mut cfg = NexusConfig::load_from(&config_path)?;
                let removed = cfg.remove_local(&pid)?;
                cfg.save_to(&config_path)?;

                if cli.json {
                    write_json(&removed)?;
                } else {
                    write_stdout(&format!(
                        "Removed provider '{}' from configuration (files on disk were untouched).",
                        removed.id
                    ));
                }
            }

            ProviderCommands::Info { id } => {
                let pid = ProviderId::new(&id)?;
                let cfg = NexusConfig::load_from(&config_path)?;
                let (registry, _) = load_registry(&cfg);
                let provider = registry.get(&pid)?;
                let desc = provider.descriptor();
                let health = provider.health().await;
                let quota = provider.quota().await?;

                if cli.json {
                    #[derive(Serialize)]
                    struct InfoOut {
                        descriptor: nexus_core::ProviderDescriptor,
                        health: nexus_core::ProviderHealth,
                        quota: nexus_core::QuotaInfo,
                    }
                    write_json(&InfoOut {
                        descriptor: desc,
                        health,
                        quota,
                    })?;
                } else {
                    write_stdout(&format!("ID:           {}", desc.id));
                    write_stdout(&format!("Name:         {}", desc.display_name));
                    write_stdout(&format!("Kind:         {}", desc.kind));
                    write_stdout(&format!("Location:     {}", desc.location));
                    write_stdout(&format!("Health:       {health:?}"));
                    write_stdout(&format!(
                        "Capabilities: read={} write={} list={} stat={} mkdir={} delete={} copy={} rename={} range={} quota={}",
                        desc.capabilities.read,
                        desc.capabilities.write,
                        desc.capabilities.list,
                        desc.capabilities.stat,
                        desc.capabilities.create_dir,
                        desc.capabilities.delete,
                        desc.capabilities.copy,
                        desc.capabilities.rename,
                        desc.capabilities.range_read,
                        desc.capabilities.quota_reporting
                    ));
                }
            }
        },

        Commands::Ls { path } => {
            let vp = VirtualPath::parse(&path)?;
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, _) = load_registry(&cfg);

            if vp.is_root() {
                let descriptors = registry.descriptors()?;
                if cli.json {
                    write_json(&descriptors)?;
                } else if descriptors.is_empty() {
                    write_stdout("Namespace root '/' is empty (no providers configured).");
                } else {
                    for d in descriptors {
                        write_stdout(&format!("dir   /{}/  ({})", d.id, d.display_name));
                    }
                }
            } else {
                let (provider, rel_path) = registry.resolve(&vp)?;
                let entries = provider.list(&rel_path).await?;
                if cli.json {
                    write_json(&entries)?;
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
                }
            }
        }

        Commands::Stat { path } => {
            let vp = VirtualPath::parse(&path)?;
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, _) = load_registry(&cfg);
            let (provider, rel_path) = registry.resolve(&vp)?;
            let meta = provider.stat(&rel_path).await?;

            if cli.json {
                write_json(&meta)?;
            } else {
                write_stdout(&format!("Path:     {vp}"));
                write_stdout(&format!("Name:     {}", meta.name));
                write_stdout(&format!("Kind:     {:?}", meta.kind));
                write_stdout(&format!(
                    "Size:     {}",
                    meta.size_bytes
                        .map_or_else(|| "-".to_owned(), |s| format!("{s} bytes"))
                ));
                if let Some(ts) = meta.modified_at {
                    write_stdout(&format!("Modified: {ts}"));
                }
            }
        }

        Commands::Mkdir { path } => {
            let vp = VirtualPath::parse(&path)?;
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, _) = load_registry(&cfg);
            let (provider, rel_path) = registry.resolve(&vp)?;
            provider.create_dir(&rel_path).await?;
            if cli.json {
                write_json(&serde_json::json!({ "created": vp.as_str() }))?;
            } else {
                write_stdout(&format!("Created directory {vp}"));
            }
        }

        Commands::Upload {
            local_src,
            virtual_dst,
            transfer,
        } => {
            let dst_vp = VirtualPath::parse(&virtual_dst)?;
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, _) = load_registry(&cfg);
            let (dst_provider, dst_rel) = registry.resolve(&dst_vp)?;
            let opts = transfer.to_options();
            let cb = make_progress_cb(!cli.json);
            let summary = upload_local_file(
                &local_src,
                dst_provider.as_ref(),
                &dst_rel,
                &dst_vp,
                &opts,
                &cancel,
                cb.as_ref(),
            )
            .await?;
            if !cli.json && cb.is_some() {
                let _ = writeln!(std::io::stderr());
            }
            if cli.json {
                write_json(&summary)?;
            } else if summary.skipped {
                write_stdout(&format!("Skipped existing destination {dst_vp}"));
            } else {
                write_stdout(&format!(
                    "Uploaded {} bytes -> {dst_vp}",
                    summary.bytes_transferred
                ));
            }
        }

        Commands::Download {
            virtual_src,
            local_dst,
            transfer,
        } => {
            let src_vp = VirtualPath::parse(&virtual_src)?;
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, _) = load_registry(&cfg);
            let (src_provider, src_rel) = registry.resolve(&src_vp)?;
            let opts = transfer.to_options();
            let cb = make_progress_cb(!cli.json);
            let summary = download_to_local_file(
                src_provider.as_ref(),
                &src_rel,
                &src_vp,
                &local_dst,
                &opts,
                &cancel,
                cb.as_ref(),
            )
            .await?;
            if !cli.json && cb.is_some() {
                let _ = writeln!(std::io::stderr());
            }
            if cli.json {
                write_json(&summary)?;
            } else if summary.skipped {
                write_stdout(&format!(
                    "Skipped existing destination {}",
                    local_dst.display()
                ));
            } else {
                write_stdout(&format!(
                    "Downloaded {} bytes -> {}",
                    summary.bytes_transferred,
                    local_dst.display()
                ));
            }
        }

        Commands::Copy { src, dst, transfer } => {
            let src_vp = VirtualPath::parse(&src)?;
            let dst_vp = VirtualPath::parse(&dst)?;
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, _) = load_registry(&cfg);
            let (src_provider, src_rel) = registry.resolve(&src_vp)?;
            let (dst_provider, dst_rel) = registry.resolve(&dst_vp)?;
            let opts = transfer.to_options();
            let cb = make_progress_cb(!cli.json);
            let summary = copy_between_providers(
                src_provider.as_ref(),
                &src_rel,
                &src_vp,
                dst_provider.as_ref(),
                &dst_rel,
                &dst_vp,
                &opts,
                &cancel,
                cb.as_ref(),
            )
            .await?;
            if !cli.json && cb.is_some() {
                let _ = writeln!(std::io::stderr());
            }
            if cli.json {
                write_json(&summary)?;
            } else if summary.skipped {
                write_stdout(&format!("Skipped existing destination {dst_vp}"));
            } else {
                write_stdout(&format!(
                    "Copied {} bytes: {src_vp} -> {dst_vp}",
                    summary.bytes_transferred
                ));
            }
        }

        Commands::Rename {
            src,
            dst,
            overwrite,
            skip,
        } => {
            let src_vp = VirtualPath::parse(&src)?;
            let dst_vp = VirtualPath::parse(&dst)?;
            let (src_id, src_rel): (ProviderId, ProviderPath) =
                src_vp
                    .resolve()?
                    .ok_or_else(|| NexusError::InvalidVirtualPath {
                        path: src_vp.to_string(),
                        reason: "cannot rename namespace root".to_owned(),
                    })?;
            let (dst_id, dst_rel): (ProviderId, ProviderPath) =
                dst_vp
                    .resolve()?
                    .ok_or_else(|| NexusError::InvalidVirtualPath {
                        path: dst_vp.to_string(),
                        reason: "cannot rename to namespace root".to_owned(),
                    })?;
            if src_id != dst_id {
                return Err(NexusError::UnsupportedOperation {
                    provider: src_id.to_string(),
                    operation: "cross-provider rename/move is deferred until Phase 4 durable journal; use 'copy' then verified 'delete'".to_owned(),
                });
            }
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, _) = load_registry(&cfg);
            let provider = registry.get(&src_id)?;
            provider
                .rename(&src_rel, &dst_rel, overwrite_from_flags(overwrite, skip))
                .await?;
            if cli.json {
                write_json(&serde_json::json!({ "from": src_vp.as_str(), "to": dst_vp.as_str() }))?;
            } else {
                write_stdout(&format!("Renamed {src_vp} -> {dst_vp}"));
            }
        }

        Commands::Delete { path, dir, yes } => {
            let vp = VirtualPath::parse(&path)?;
            if !yes {
                return Err(NexusError::ConfirmationRequired {
                    action: format!(
                        "re-run with --yes to permanently delete {}{}",
                        if dir { "empty directory " } else { "file " },
                        vp
                    ),
                });
            }
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, _) = load_registry(&cfg);
            let (provider, rel_path) = registry.resolve(&vp)?;
            if dir {
                provider.delete_empty_dir(&rel_path).await?;
            } else {
                provider.delete_file(&rel_path).await?;
            }
            if cli.json {
                write_json(&serde_json::json!({ "deleted": vp.as_str(), "dir": dir }))?;
            } else {
                write_stdout(&format!("Deleted {vp}"));
            }
        }

        Commands::Doctor => {
            let config_exists = config_path.exists();
            let cfg = NexusConfig::load_from(&config_path)?;
            let (registry, mut unavailable) = load_registry(&cfg);
            let mut items = Vec::new();
            let mut healthy_count = 0usize;
            for desc in registry.descriptors()? {
                let provider = registry.get(&desc.id)?;
                let health = provider.health().await;
                if health == nexus_core::ProviderHealth::Online {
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
                    .filter(|i| i.health != nexus_core::ProviderHealth::Online)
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

            if cli.json {
                write_json(&report)?;
            } else {
                write_stdout("Alpha Nexus Doctor");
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
            }
        }
    }

    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    match run_command(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::debug!(error = %err, "command failed");
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(stderr, "error: {err}");
            ExitCode::from(err.exit_code())
        }
    }
}
