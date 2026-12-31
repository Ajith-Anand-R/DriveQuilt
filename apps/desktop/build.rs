//! Optional zero-dependency Windows version resource & icon embedder.
//!
//! Invokes the Windows SDK `rc.exe` only when building for Windows and `rc.exe` is available,
//! so Linux/macOS and minimal environments continue building without extra dependencies.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/drivequilt.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Some(rc_exe) = find_rc_exe() else {
        println!(
            "cargo:warning=rc.exe not found; skipping Windows icon/version resource embedding"
        );
        return;
    };
    let Ok(out_dir_raw) = std::env::var("OUT_DIR") else {
        return;
    };
    let out_dir = PathBuf::from(out_dir_raw);
    let ico_path = out_dir.join("drivequilt.ico");
    let rc_path = out_dir.join("drivequilt.rc");
    let res_path = out_dir.join("drivequilt.res");

    let bundled_ico = PathBuf::from("assets").join("drivequilt.ico");
    if bundled_ico.exists() {
        if std::fs::copy(&bundled_ico, &ico_path).is_err() {
            return;
        }
    } else {
        println!("cargo:warning=assets/drivequilt.ico missing; skipping icon embedding");
        return;
    }

    let version_str = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_owned());
    let (maj, min, pat) = parse_version(&version_str);
    let ico_escaped = ico_path.display().to_string().replace('\\', "\\\\");
    let rc_contents = format!(
        r#"1 ICON "{ico_escaped}"
1 VERSIONINFO
FILEVERSION {maj},{min},{pat},0
PRODUCTVERSION {maj},{min},{pat},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "Alpha Innovations"
            VALUE "FileDescription", "DriveQuilt - Universal File Explorer and Intelligent Storage Platform"
            VALUE "FileVersion", "{version_str}"
            VALUE "InternalName", "drivequilt-desktop"
            VALUE "LegalCopyright", "Copyright (c) 2026 Alpha Innovations. Licensed under MIT OR Apache-2.0."
            VALUE "OriginalFilename", "drivequilt-desktop.exe"
            VALUE "ProductName", "DriveQuilt"
            VALUE "ProductVersion", "{version_str}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    if std::fs::write(&rc_path, rc_contents).is_err() {
        return;
    }

    let status = std::process::Command::new(rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status();
    if let Ok(st) = status
        && st.success()
    {
        println!(
            "cargo:rustc-link-arg-bin=drivequilt-desktop={}",
            res_path.display()
        );
    } else {
        println!("cargo:warning=rc.exe failed; proceeding without embedded Windows resources");
    }
}

fn parse_version(v: &str) -> (u16, u16, u16) {
    let numeric = v.split('-').next().unwrap_or(v);
    let mut parts = numeric.split('.');
    let maj = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let min = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
    let pat = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (maj, min, pat)
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(st) = std::process::Command::new("where").arg("rc.exe").output()
        && st.status.success()
        && let Some(line) = String::from_utf8_lossy(&st.stdout).lines().next()
    {
        let p = PathBuf::from(line.trim());
        if p.exists() {
            return Some(p);
        }
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let rd = std::fs::read_dir(kits_bin).ok()?;
    let mut candidates: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.exists())
        .collect();
    candidates.sort();
    candidates.pop()
}
