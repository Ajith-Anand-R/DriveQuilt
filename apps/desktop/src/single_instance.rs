//! Per-user single-instance coordination, loopback activation forwarding,
//! and clean `--uninstall` handling for `RustyFiles` community add-on compliance.
//!
//! Security & isolation invariants:
//! - Binds strictly to `127.0.0.1:<ephemeral_port>` with a CSPRNG session token.
//! - Lock filename hashes the active config/DB profile so normal and test
//!   instances stay completely separate.
//! - Handles `--uninstall` **before** acquiring a lock or opening any window.
//! - Never deletes user documents, backups, or settings during uninstall.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Parsed startup arguments passed by direct launch or `RustyFiles` launcher.
#[derive(Debug, Clone, Default)]
pub(crate) struct LaunchOptions {
    /// Launch directly in dedicated `DriveQuilt Protection` mode.
    pub(crate) protection_mode: bool,
    /// Optional `--theme` value (`system`, `light`, `dark`, `black`).
    pub(crate) theme_arg: Option<String>,
    /// Optional `--lang` value.
    pub(crate) lang_arg: Option<String>,
    /// `--uninstall` cleanup flag (handled before opening any window).
    pub(crate) uninstall: bool,
}

impl LaunchOptions {
    /// Parses CLI arguments tolerantly, ignoring unknown arguments as required
    /// by the `RustyFiles` add-on specification.
    #[must_use]
    pub(crate) fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut opts = Self::default();
        let mut iter = args.into_iter().skip(1);
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--uninstall" => opts.uninstall = true,
                "--protection" | "--backup" => opts.protection_mode = true,
                "--mode" => {
                    if let Some(val) = iter.next()
                        && val.eq_ignore_ascii_case("protection")
                    {
                        opts.protection_mode = true;
                    }
                }
                "--theme" => {
                    opts.theme_arg = iter.next();
                }
                "--lang" => {
                    opts.lang_arg = iter.next();
                }
                _ => {
                    if let Some(val) = arg.strip_prefix("--mode=") {
                        if val.eq_ignore_ascii_case("protection") {
                            opts.protection_mode = true;
                        }
                    } else if let Some(val) = arg.strip_prefix("--theme=") {
                        opts.theme_arg = Some(val.to_owned());
                    } else if let Some(val) = arg.strip_prefix("--lang=") {
                        opts.lang_arg = Some(val.to_owned());
                    }
                }
            }
        }
        opts
    }
}

/// Incoming activation or shutdown message forwarded from a second launch or `--uninstall`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct InstanceCommand {
    pub(crate) token: String,
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) protection_mode: bool,
    #[serde(default)]
    pub(crate) theme_arg: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LockInfo {
    port: u16,
    token: String,
    pid: u32,
}

/// Outcome of attempting to become the primary process instance.
pub(crate) enum InstanceAcquire {
    /// This process is now the primary instance.
    Primary,
    /// Another instance was already running and accepted our forwarded request.
    ForwardedAndExit,
}

static PENDING_COMMANDS: OnceLock<Arc<Mutex<Vec<InstanceCommand>>>> = OnceLock::new();
static ACTIVE_LOCK_PATH: OnceLock<PathBuf> = OnceLock::new();

fn queue() -> &'static Arc<Mutex<Vec<InstanceCommand>>> {
    PENDING_COMMANDS.get_or_init(|| Arc::new(Mutex::new(Vec::new())))
}

/// Computes a profile-scoped lock path so test instances (`DRIVEQUILT_CONFIG`/`DRIVEQUILT_DB`)
/// never collide with normal user instances.
fn lock_file_path() -> PathBuf {
    let profile_key = format!(
        "{}|{}|{}",
        std::env::var("DRIVEQUILT_CONFIG").unwrap_or_default(),
        std::env::var("DRIVEQUILT_DB").unwrap_or_default(),
        std::env::var("RUSTYFILES_CONFIG_DIR").unwrap_or_default()
    );
    let digest = blake3::hash(profile_key.as_bytes()).to_hex();
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_RUNTIME_DIR"))
        .map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("DriveQuilt")
        .join(format!("instance-{}.lock", &digest[..12]))
}

/// Executes clean, idempotent `--uninstall` teardown before opening any window.
///
/// 1. Signals any running copy of this profile to save and stop.
/// 2. Removes only `DriveQuilt`'s own optional auto-start Run registry entry (Windows).
/// 3. Removes the profile instance lock file.
/// 4. Leaves all user documents, backups, and settings completely untouched.
pub(crate) fn run_uninstall() {
    let lock_path = lock_file_path();
    if let Some(info) = read_lock_info(&lock_path) {
        let _ = send_command(
            &info,
            &InstanceCommand {
                token: info.token.clone(),
                kind: "quit".to_owned(),
                protection_mode: false,
                theme_arg: None,
            },
        );
        std::thread::sleep(Duration::from_millis(350));
    }

    #[cfg(windows)]
    {
        // Only remove DriveQuilt's own optional per-user Run entry if registered.
        let _ = std::process::Command::new("reg")
            .args([
                "delete",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "DriveQuiltProtection",
                "/f",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    if lock_path.exists() {
        let _ = std::fs::remove_file(&lock_path);
    }
}

/// Acquires single-instance ownership or forwards the launch request to the running copy.
pub(crate) fn acquire_or_forward(opts: &LaunchOptions) -> InstanceAcquire {
    let lock_path = lock_file_path();
    if let Some(info) = read_lock_info(&lock_path)
        && send_command(
            &info,
            &InstanceCommand {
                token: info.token.clone(),
                kind: "activate".to_owned(),
                protection_mode: opts.protection_mode,
                theme_arg: opts.theme_arg.clone(),
            },
        )
        .is_ok()
    {
        return InstanceAcquire::ForwardedAndExit;
    }

    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        return InstanceAcquire::Primary;
    };
    let Ok(addr) = listener.local_addr() else {
        return InstanceAcquire::Primary;
    };

    let token = uuid::Uuid::now_v7().to_string();
    let info = LockInfo {
        port: addr.port(),
        token: token.clone(),
        pid: std::process::id(),
    };
    if let Some(parent) = lock_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec(&info) {
        let _ = std::fs::write(&lock_path, json);
    }
    let _ = ACTIVE_LOCK_PATH.set(lock_path);

    let q = Arc::clone(queue());
    let _ = std::thread::Builder::new()
        .name("dq-single-instance".to_owned())
        .spawn(move || {
            for incoming in listener.incoming().flatten() {
                let mut stream = incoming;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = Vec::with_capacity(512);
                if (&stream).take(4096).read_to_end(&mut buf).is_err() {
                    continue;
                }
                let Ok(cmd) = serde_json::from_slice::<InstanceCommand>(&buf) else {
                    continue;
                };
                if cmd.token != token {
                    continue;
                }
                let _ = stream.write_all(b"OK");
                let is_quit = cmd.kind == "quit";
                if let Ok(mut guard) = q.lock() {
                    guard.push(cmd);
                }
                if is_quit {
                    break;
                }
            }
        });

    InstanceAcquire::Primary
}

/// Drains pending activation/quit commands received from secondary launches.
#[must_use]
pub(crate) fn drain_commands() -> Vec<InstanceCommand> {
    queue()
        .lock()
        .map_or_else(|_| Vec::new(), |mut g| std::mem::take(&mut *g))
}

/// Removes the lock file when the primary instance exits cleanly.
pub(crate) fn cleanup_lock() {
    if let Some(path) = ACTIVE_LOCK_PATH.get()
        && let Some(info) = read_lock_info(path)
        && info.pid == std::process::id()
    {
        let _ = std::fs::remove_file(path);
    }
}

fn read_lock_info(path: &std::path::Path) -> Option<LockInfo> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn send_command(info: &LockInfo, cmd: &InstanceCommand) -> std::io::Result<()> {
    let addr = format!("127.0.0.1:{}", info.port);
    let mut stream = TcpStream::connect_timeout(
        &addr
            .parse()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?,
        Duration::from_millis(500),
    )?;
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let body = serde_json::to_vec(cmd).map_err(std::io::Error::other)?;
    stream.write_all(&body)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut resp = [0u8; 4];
    let n = stream.read(&mut resp)?;
    if n >= 2 && &resp[..2] == b"OK" {
        Ok(())
    } else {
        Err(std::io::Error::other("instance rejected request"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rustyfiles_and_protection_launch_args() {
        let opts = LaunchOptions::from_args([
            "drivequilt.exe".to_owned(),
            "--mode".to_owned(),
            "protection".to_owned(),
            "--theme".to_owned(),
            "light".to_owned(),
            "--lang".to_owned(),
            "en".to_owned(),
            "--unknown-flag".to_owned(),
        ]);
        assert!(opts.protection_mode);
        assert_eq!(opts.theme_arg.as_deref(), Some("light"));
        assert_eq!(opts.lang_arg.as_deref(), Some("en"));
        assert!(!opts.uninstall);

        let u = LaunchOptions::from_args(["drivequilt.exe".to_owned(), "--uninstall".to_owned()]);
        assert!(u.uninstall);
    }
}
