//! Continuous real-time filesystem watcher powered by vendored Apache-2.0
//! `sd-fs-watcher` (`spacedriveapp/spacedrive` @ `3abbaaa8`).
//!
//! Uses an event-driven `tokio::sync::Notify` wake signal alongside the watcher
//! event channel so idle CPU usage stays near zero while folder switches and shutdown
//! remain immediate.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use drivequilt_native_index::sd_fs_watcher::{FsEvent, FsWatcher, WatchConfig, WatcherConfig};
use tokio::sync::Notify;

/// Live telemetry snapshot surfaced in the desktop UI.
#[derive(Debug, Clone, Default)]
pub(crate) struct WatcherSnapshot {
    /// Currently watched OS directory path, if any.
    pub(crate) watched_path: Option<PathBuf>,
    /// Whether the underlying `sd-fs-watcher` loop is actively running.
    pub(crate) active: bool,
    /// Total filesystem events delivered during the current session.
    pub(crate) events_total: u64,
    /// Most recent event path (basename or short path).
    pub(crate) last_event_name: Option<String>,
    /// Monotonic sequence counter bumped whenever a new debounced refresh is due.
    pub(crate) refresh_seq: u64,
}

struct SharedState {
    snapshot: WatcherSnapshot,
    desired_path: Option<PathBuf>,
    shutdown: bool,
}

struct WatcherHandle {
    state: Arc<Mutex<SharedState>>,
    wake: Arc<Notify>,
}

static HANDLE: OnceLock<WatcherHandle> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();

fn handle() -> &'static WatcherHandle {
    HANDLE.get_or_init(|| WatcherHandle {
        state: Arc::new(Mutex::new(SharedState {
            snapshot: WatcherSnapshot::default(),
            desired_path: None,
            shutdown: false,
        })),
        wake: Arc::new(Notify::new()),
    })
}

/// Ensures the single background `sd-fs-watcher` runtime thread is running.
pub(crate) fn ensure_started() {
    STARTED.get_or_init(|| {
        let h = handle();
        let state = Arc::clone(&h.state);
        let wake = Arc::clone(&h.wake);
        let _ = std::thread::Builder::new()
            .name("dq-sd-watcher".to_owned())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(run_watcher_loop(state, wake));
            });
    });
}

/// Updates the single active local directory watched by Spacedrive `FsWatcher`.
///
/// Passing `None` cleanly unwatches the previous folder without stopping the service.
pub(crate) fn set_watched_dir(path: Option<PathBuf>) {
    ensure_started();
    let h = handle();
    if let Ok(mut guard) = h.state.lock() {
        if guard.desired_path == path {
            return;
        }
        guard.desired_path = path;
    }
    h.wake.notify_one();
}

/// Requests clean shutdown of the background `FsWatcher` (called on app exit).
#[allow(dead_code)]
pub(crate) fn shutdown() {
    if let Some(h) = HANDLE.get() {
        if let Ok(mut guard) = h.state.lock() {
            guard.shutdown = true;
            guard.desired_path = None;
        }
        h.wake.notify_one();
    }
}

/// Returns the latest watcher status snapshot for UI display.
#[must_use]
pub(crate) fn snapshot() -> WatcherSnapshot {
    handle()
        .state
        .lock()
        .map_or_else(|_| WatcherSnapshot::default(), |g| g.snapshot.clone())
}

async fn run_watcher_loop(state: Arc<Mutex<SharedState>>, wake: Arc<Notify>) {
    let watcher = FsWatcher::new(WatcherConfig::default());
    if watcher.start().await.is_err() {
        return;
    }
    let mut rx = watcher.subscribe();
    let mut current: Option<PathBuf> = None;
    let mut last_refresh = Instant::now();

    if let Ok(mut guard) = state.lock() {
        guard.snapshot.active = true;
    }

    loop {
        let (desired, shutdown) = state
            .lock()
            .map_or((None, true), |g| (g.desired_path.clone(), g.shutdown));
        if shutdown {
            break;
        }
        if desired != current {
            if let Some(prev) = current.take() {
                let _ = watcher.unwatch(&prev).await;
            }
            if let Some(next) = desired.clone()
                && watcher.watch(&next, WatchConfig::shallow()).await.is_ok()
            {
                current = Some(next);
            }
            if let Ok(mut guard) = state.lock() {
                guard.snapshot.watched_path.clone_from(&current);
            }
        }

        tokio::select! {
            () = wake.notified() => {}
            recv = rx.recv() => {
                if let Ok(ev) = recv {
                    handle_event(&state, &ev, &mut last_refresh);
                }
            }
        }
    }

    if let Some(prev) = current.take() {
        let _ = watcher.unwatch(&prev).await;
    }
    let _ = watcher.stop().await;
    if let Ok(mut guard) = state.lock() {
        guard.snapshot.active = false;
        guard.snapshot.watched_path = None;
    }
}

fn handle_event(state: &Arc<Mutex<SharedState>>, ev: &FsEvent, last_refresh: &mut Instant) {
    let name = ev
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    if let Ok(mut guard) = state.lock() {
        guard.snapshot.events_total = guard.snapshot.events_total.saturating_add(1);
        guard.snapshot.last_event_name = name;
        if last_refresh.elapsed() >= Duration::from_millis(450) {
            *last_refresh = Instant::now();
            guard.snapshot.refresh_seq = guard.snapshot.refresh_seq.saturating_add(1);
        }
    }
}
