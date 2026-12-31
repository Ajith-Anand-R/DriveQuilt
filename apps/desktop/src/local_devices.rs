//! Zero-setup local drive & Quick Access discovery plus unified OS/virtual path helpers.
//!
//! Allows users to browse local drives (`C:\`, `D:\`, USB sticks, mapped shares) and
//! standard folders (`Desktop`, `Downloads`, `Documents`, `Pictures`, `Music`, `Videos`)
//! immediately without manually connecting them as storage providers first.

use std::path::{Path, PathBuf};

use drivequilt_native_ops::{NativeEntryKind, VolumeInfo, VolumeKind};

use crate::backend::{ExplorerEntry, ExplorerListing};
use crate::format::{join_virtual_path, parent_virtual_path, path_breadcrumbs};

/// Recognizable category for user Quick Access folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuickFolderKind {
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
}

/// Discovered OS Quick Access folder shown on Home and in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuickAccessFolder {
    pub(crate) label: &'static str,
    pub(crate) kind: QuickFolderKind,
    pub(crate) path: String,
}

/// Snapshot of automatically discovered OS volumes, user folders, WSL distros, and optional rclone remotes.
#[derive(Debug, Clone, Default)]
pub(crate) struct LocalDevicesSnapshot {
    pub(crate) quick_access: Vec<QuickAccessFolder>,
    pub(crate) local_drives: Vec<VolumeInfo>,
    pub(crate) removable_drives: Vec<VolumeInfo>,
    pub(crate) network_drives: Vec<VolumeInfo>,
    /// Discovered WSL distributions accessible via `\\wsl.localhost\<distro>`.
    pub(crate) wsl_distros: Vec<String>,
    /// Optional user-configured `rclone` remotes (discovered read-only if `rclone` is on PATH).
    pub(crate) rclone_remotes: Vec<String>,
}

/// Returns `true` when `path` refers to a direct native OS path (e.g. `C:\Users` or `\\srv\share`).
#[must_use]
pub(crate) fn is_os_path(path: &str) -> bool {
    let p = path.trim();
    if p.len() >= 2 && p.as_bytes()[0].is_ascii_alphabetic() && p.as_bytes()[1] == b':' {
        return true;
    }
    if p.starts_with(r"\\") {
        return true;
    }
    #[cfg(not(windows))]
    if let Some(rest) = p.strip_prefix("os:") {
        return rest.starts_with('/');
    }
    false
}

/// Normalizes a user-typed OS path for clean consistent navigation.
#[must_use]
pub(crate) fn normalize_os_path(path: &str) -> String {
    let trimmed = path.trim().strip_prefix(r"\\?\").unwrap_or(path.trim());
    if trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
    {
        return format!("{}\\", trimmed.to_ascii_uppercase());
    }
    #[cfg(windows)]
    {
        let mut s = trimmed.replace('/', "\\");
        if s.len() >= 2 && s.as_bytes()[1] == b':' {
            if let Some(first) = s.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            if s.len() == 2 {
                s.push('\\');
            }
        }
        while s.len() > 3 && s.ends_with('\\') {
            s.pop();
        }
        s
    }
    #[cfg(not(windows))]
    {
        trimmed.to_owned()
    }
}

/// Returns the parent directory for either a direct OS path or a unified virtual path.
#[must_use]
pub(crate) fn parent_explorer_path(path: &str) -> String {
    if is_os_path(path) {
        let norm = normalize_os_path(path);
        // Drive root like `C:\` steps back up to `/` (All Files / Drives).
        if norm.len() <= 3 && norm.as_bytes().get(1) == Some(&b':') {
            return "/".to_owned();
        }
        let p = Path::new(&norm);
        match p.parent() {
            Some(parent) => {
                let s = parent.to_string_lossy().into_owned();
                if s.is_empty() {
                    "/".to_owned()
                } else {
                    normalize_os_path(&s)
                }
            }
            None => "/".to_owned(),
        }
    } else {
        parent_virtual_path(path)
    }
}

/// Joins a child entry name onto either a direct OS path or a unified virtual path.
#[must_use]
pub(crate) fn join_explorer_path(base: &str, child: &str) -> String {
    if is_os_path(base) {
        let norm = normalize_os_path(base);
        let sep = if norm.ends_with('\\') || norm.ends_with('/') {
            ""
        } else if cfg!(windows) {
            "\\"
        } else {
            "/"
        };
        format!("{norm}{sep}{}", child.trim_matches(['\\', '/']))
    } else {
        join_virtual_path(base, child)
    }
}

/// Produces `(label, full_path)` breadcrumbs for either direct OS paths or virtual paths.
#[must_use]
pub(crate) fn explorer_breadcrumbs(path: &str) -> Vec<(String, String)> {
    if is_os_path(path) {
        let norm = normalize_os_path(path);
        let mut out = Vec::new();
        if norm.len() >= 2 && norm.as_bytes()[1] == b':' {
            let drive_label = format!("{}:", &norm[..1]);
            let drive_root = format!("{}:\\", &norm[..1]);
            out.push((drive_label, drive_root.clone()));
            let rest = norm.get(3..).unwrap_or("");
            let mut acc = drive_root;
            for seg in rest.split(['\\', '/']).filter(|s| !s.is_empty()) {
                if !acc.ends_with('\\') {
                    acc.push('\\');
                }
                acc.push_str(seg);
                out.push((seg.to_owned(), acc.clone()));
            }
            return out;
        }
        for seg in norm.split(['\\', '/']).filter(|s| !s.is_empty()) {
            out.push((seg.to_owned(), norm.clone()));
        }
        return out;
    }
    path_breadcrumbs(path)
}

/// Returns a concise display label for tabs and headers.
#[must_use]
pub(crate) fn explorer_tab_label(path: &str) -> String {
    let p = path.trim();
    if p == "/" || p.is_empty() {
        return "All Files".to_owned();
    }
    if is_os_path(p) {
        let norm = normalize_os_path(p);
        if norm.len() <= 3 && norm.as_bytes().get(1) == Some(&b':') {
            return format!("Local Disk ({}:)", &norm[..1]);
        }
        return norm
            .trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&norm)
            .to_owned();
    }
    p.rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or("All Files")
        .to_owned()
}

/// Discovers mounted OS volumes and standard user Quick Access folders off the UI thread.
pub(crate) async fn discover_local_devices() -> LocalDevicesSnapshot {
    tokio::task::spawn_blocking(discover_local_devices_sync)
        .await
        .unwrap_or_default()
}

/// Synchronous discovery helper executed inside `spawn_blocking`.
#[must_use]
pub(crate) fn discover_local_devices_sync() -> LocalDevicesSnapshot {
    let mut local_drives = Vec::new();
    let mut removable_drives = Vec::new();
    let mut network_drives = Vec::new();

    for vol in drivequilt_native_ops::list_volumes() {
        match vol.kind {
            VolumeKind::Fixed | VolumeKind::RamDisk | VolumeKind::Unknown => local_drives.push(vol),
            VolumeKind::Removable | VolumeKind::Optical => removable_drives.push(vol),
            VolumeKind::Remote => network_drives.push(vol),
        }
    }

    let quick_access = discover_quick_access_folders();
    let wsl_distros = discover_wsl_distros();
    let rclone_remotes = discover_rclone_remotes();

    LocalDevicesSnapshot {
        quick_access,
        local_drives,
        removable_drives,
        network_drives,
        wsl_distros,
        rclone_remotes,
    }
}

/// Discovers installed WSL distributions via `\\wsl.localhost` on Windows (zero subprocesses).
#[must_use]
pub(crate) fn discover_wsl_distros() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(r"\\wsl.localhost") {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.is_empty() && !name.starts_with('.') {
                    out.push(name);
                }
            }
        }
        out.sort();
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Read-only probe for pre-existing user `rclone` remotes (HyperDrive-compatible cloud mounts).
/// Returns an empty list cleanly if `rclone` is not installed. Never spawns a daemon or modifies config.
#[must_use]
pub(crate) fn discover_rclone_remotes() -> Vec<String> {
    let Ok(output) = std::process::Command::new("rclone")
        .arg("listremotes")
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| l.trim_end_matches(':').to_owned())
        .collect()
}

/// Finds standard user shell folders that actually exist on disk.
#[must_use]
pub(crate) fn discover_quick_access_folders() -> Vec<QuickAccessFolder> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    let Some(home) = home else {
        return Vec::new();
    };
    let candidates = [
        ("Desktop", QuickFolderKind::Desktop, "Desktop"),
        ("Downloads", QuickFolderKind::Downloads, "Downloads"),
        ("Documents", QuickFolderKind::Documents, "Documents"),
        ("Pictures", QuickFolderKind::Pictures, "Pictures"),
        ("Music", QuickFolderKind::Music, "Music"),
        ("Videos", QuickFolderKind::Videos, "Videos"),
    ];
    let mut out = Vec::new();
    for (label, kind, sub) in candidates {
        let dir = home.join(sub);
        if dir.is_dir() {
            let path_str = dir.to_string_lossy().into_owned();
            out.push(QuickAccessFolder {
                label,
                kind,
                path: path_str,
            });
        }
    }
    out
}

/// Fast non-blocking native directory listing for direct OS paths (`C:\...`).
pub(crate) async fn list_os_dir(
    path: String,
    show_hidden: bool,
) -> Result<ExplorerListing, String> {
    let norm = normalize_os_path(&path);
    let norm_clone = norm.clone();
    let entries = tokio::task::spawn_blocking(move || -> Result<Vec<ExplorerEntry>, String> {
        let native = drivequilt_native_ops::list_dir_all(Path::new(&norm_clone))
            .map_err(|e| format!("Cannot open '{norm_clone}': {e}"))?;
        let mut out = Vec::with_capacity(native.len());
        for item in native {
            let is_hidden = item.is_hidden() || item.name.starts_with('.');
            if !show_hidden && is_hidden {
                continue;
            }
            let is_dir = matches!(item.kind, NativeEntryKind::Directory);
            let kind_label = match item.kind {
                NativeEntryKind::Directory => "dir",
                NativeEntryKind::File => "file",
                NativeEntryKind::Symlink => "link",
            }
            .to_owned();
            let full_path = join_explorer_path(&norm_clone, &item.name);
            out.push(ExplorerEntry {
                name: item.name,
                virtual_path: full_path,
                provider_id: "local".to_owned(),
                is_dir,
                kind_label,
                size_bytes: (!is_dir).then_some(item.size_bytes),
                modified_at: item.modified_ms,
            });
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(ExplorerListing {
        path: norm,
        is_offline_cache: false,
        entries,
    })
}

/// Creates a new folder at a direct OS path off the UI thread.
pub(crate) async fn create_os_dir(parent_path: String, name: String) -> Result<String, String> {
    let clean = name.trim();
    if clean.is_empty() || clean.contains(['/', '\\', '\0']) {
        return Err("Enter a valid folder name without path separators.".to_owned());
    }
    let target = PathBuf::from(join_explorer_path(&parent_path, clean));
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir(&target)
            .map_err(|e| format!("Could not create folder '{}': {e}", target.display()))?;
        Ok(target.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Reads a bounded UTF-8 text preview from a direct OS file path.
pub(crate) async fn read_os_preview(path: String) -> Result<crate::backend::FilePreview, String> {
    const MAX_BYTES: usize = 16 * 1024;
    let p_clone = path.clone();
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut f = std::fs::File::open(&p_clone).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; MAX_BYTES + 1];
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        let truncated = n > MAX_BYTES;
        buf.truncate(n.min(MAX_BYTES));
        let text = String::from_utf8_lossy(&buf).into_owned();
        Ok(crate::backend::FilePreview {
            virtual_path: p_clone,
            text,
            truncated,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_normalizes_os_paths() {
        assert!(is_os_path(r"C:\Users\ajith"));
        assert!(is_os_path("d:/Downloads"));
        assert!(is_os_path(r"\\nas\share"));
        assert!(!is_os_path("/"));
        assert!(!is_os_path("/workspace/docs"));

        #[cfg(windows)]
        {
            assert_eq!(normalize_os_path("c:"), r"C:\");
            assert_eq!(normalize_os_path("c:/Users/demo/"), r"C:\Users\demo");
            assert_eq!(parent_explorer_path(r"C:\Users\demo"), r"C:\Users");
            assert_eq!(parent_explorer_path(r"C:\"), "/");
            assert_eq!(join_explorer_path(r"C:\", "Users"), r"C:\Users");
            assert_eq!(join_explorer_path(r"C:\Users", "demo"), r"C:\Users\demo");
            assert_eq!(
                explorer_breadcrumbs(r"C:\Users\demo"),
                vec![
                    ("C:".to_owned(), r"C:\".to_owned()),
                    ("Users".to_owned(), r"C:\Users".to_owned()),
                    ("demo".to_owned(), r"C:\Users\demo".to_owned()),
                ]
            );
            assert_eq!(explorer_tab_label(r"C:\"), "Local Disk (C:)");
            assert_eq!(explorer_tab_label(r"C:\Users\demo\Downloads"), "Downloads");
        }
    }

    #[test]
    fn virtual_paths_delegate_cleanly() {
        assert_eq!(parent_explorer_path("/workspace/sub"), "/workspace");
        assert_eq!(
            join_explorer_path("/workspace", "a.txt"),
            "/workspace/a.txt"
        );
        assert_eq!(explorer_tab_label("/"), "All Files");
        assert_eq!(explorer_tab_label("/workspace/docs"), "docs");
    }

    #[test]
    fn discovers_at_least_one_local_volume() {
        let snap = discover_local_devices_sync();
        assert_ne!(snap.local_drives.len(), 0);
    }
}
