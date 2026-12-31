//! Cross-platform `rclone` binary discovery and version inspection.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};

/// Upstream `rclone` release pinned by `DriveQuilt`'s build scripts (`scripts/build_rclone.*`).
pub const PINNED_RCLONE_VERSION: &str = "v1.75.2";

/// Metadata reported by an installed `rclone` executable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RcloneInfo {
    /// Absolute or resolved path to the `rclone` executable.
    pub binary_path: PathBuf,
    /// Reported `rclone` version string (e.g., `v1.75.2`).
    pub version: String,
    /// Reported OS/architecture line (e.g., `windows/amd64`).
    pub os_arch: Option<String>,
    /// Reported Go runtime version (e.g., `go1.27.5`).
    pub go_version: Option<String>,
    /// In-memory config flag passed to ensure zero plaintext token files on disk.
    pub config_mode: String,
}

/// Availability state returned by [`detect_rclone`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RcloneAvailability {
    /// A valid `rclone` binary was found and verified via `rclone version`.
    Available(RcloneInfo),
    /// No `rclone` binary was found in explicit path, env var, app dir, or `PATH`.
    Missing {
        /// Human-readable guidance for installing or building the pinned binary.
        hint: String,
    },
    /// A candidate binary was found but failed verification.
    Invalid {
        /// Candidate path that failed verification.
        binary_path: PathBuf,
        /// Non-secret failure reason.
        reason: String,
    },
}

/// Resolves the `rclone` binary path in deterministic priority order:
/// 1. `explicit` override path (if supplied)
/// 2. `DRIVEQUILT_RCLONE_BIN` environment variable
/// 3. Sidecar next to the current executable (`rclone[.exe]` or `bin/rclone[.exe]`)
/// 4. Entries on `PATH`
#[must_use]
pub fn find_rclone_binary(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }

    if let Ok(env_path) = std::env::var("DRIVEQUILT_RCLONE_BIN") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let candidate = PathBuf::from(trimmed);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let exe_name = binary_filename();
    if let Ok(current_exe) = std::env::current_exe()
        && let Some(dir) = current_exe.parent()
    {
        for rel in [dir.join(exe_name), dir.join("bin").join(exe_name)] {
            if rel.is_file() {
                return Some(rel);
            }
        }
    }

    find_on_path(exe_name)
}

/// Probes and verifies the `rclone` binary asynchronously without spawning a shell.
pub async fn detect_rclone(explicit: Option<&Path>) -> RcloneAvailability {
    let Some(binary_path) = find_rclone_binary(explicit) else {
        return RcloneAvailability::Missing {
            hint: format!(
                "rclone binary not found. Install rclone ({PINNED_RCLONE_VERSION}), set DRIVEQUILT_RCLONE_BIN, or run scripts/build_rclone.ps1 (Windows) / scripts/build_rclone.sh (Linux/macOS)."
            ),
        };
    };

    if !binary_path.is_file() {
        return RcloneAvailability::Invalid {
            binary_path,
            reason: "configured rclone path does not exist or is not a file".to_owned(),
        };
    }

    let mut cmd = tokio::process::Command::new(&binary_path);
    cmd.arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console_window(&mut cmd);

    let output = match tokio::time::timeout(std::time::Duration::from_secs(10), cmd.output()).await
    {
        Ok(Ok(out)) => out,
        Ok(Err(err)) => {
            return RcloneAvailability::Invalid {
                binary_path,
                reason: format!("failed to execute rclone version: {err}"),
            };
        }
        Err(_) => {
            return RcloneAvailability::Invalid {
                binary_path,
                reason: "rclone version timed out after 10s".to_owned(),
            };
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return RcloneAvailability::Invalid {
            binary_path,
            reason: format!(
                "rclone version exited with {}: {}",
                output.status,
                stderr.trim()
            ),
        };
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let (version, os_arch, go_version) = parse_version_output(&stdout);
    let Some(version) = version else {
        return RcloneAvailability::Invalid {
            binary_path,
            reason: "output did not resemble `rclone version`".to_owned(),
        };
    };

    RcloneAvailability::Available(RcloneInfo {
        binary_path,
        version,
        os_arch,
        go_version,
        config_mode: format!("in-memory ({})", super::rc::null_config_path()),
    })
}

/// Parses `rclone version` stdout lines.
#[must_use]
pub fn parse_version_output(stdout: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut version = None;
    let mut os_arch = None;
    let mut go_version = None;
    for raw in stdout.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("rclone ") {
            version = Some(rest.trim().to_owned());
        } else if let Some(rest) = line.strip_prefix("- os/arch:") {
            os_arch = Some(rest.trim().to_owned());
        } else if let Some(rest) = line.strip_prefix("- go/version:") {
            go_version = Some(rest.trim().to_owned());
        }
    }
    (version, os_arch, go_version)
}

#[cfg(windows)]
const fn binary_filename() -> &'static str {
    "rclone.exe"
}

#[cfg(not(windows))]
const fn binary_filename() -> &'static str {
    "rclone"
}

fn find_on_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(windows)]
pub(crate) fn hide_console_window(cmd: &mut tokio::process::Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn hide_console_window(_cmd: &mut tokio::process::Command) {}
