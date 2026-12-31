//! Optional zero-dependency Windows version resource & icon embedder.
//!
//! Invokes the Windows SDK `rc.exe` only when building for Windows and `rc.exe` is available,
//! so Linux/macOS and minimal environments continue building without extra dependencies.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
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

    let ico_bytes = build_multi_size_ico(&[16, 32, 48]);
    if std::fs::write(&ico_path, ico_bytes).is_err() {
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

/// Generates a minimal valid multi-resolution Windows `.ico` containing BGRA DIB frames.
fn build_multi_size_ico(sizes: &[u32]) -> Vec<u8> {
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &s in sizes {
        frames.push((s, build_dib_frame(s)));
    }
    let count = u16::try_from(frames.len()).unwrap_or(0);
    let mut out = Vec::new();
    // ICONDIR header (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // icon type
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + u32::from(count) * 16u32;
    for (s, dib) in &frames {
        let dim_b = u8::try_from(*s).unwrap_or(0);
        out.push(dim_b); // width
        out.push(dim_b); // height
        out.push(0); // color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // color planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        let len = u32::try_from(dib.len()).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset.saturating_add(len);
    }
    for (_, dib) in frames {
        out.extend_from_slice(&dib);
    }
    out
}

fn build_dib_frame(size: u32) -> Vec<u8> {
    let w = size as usize;
    let h = size as usize;
    let mask_stride = (w.div_ceil(32)) * 4;
    let xor_size = w * h * 4;
    let and_size = mask_stride * h;
    let mut buf = Vec::with_capacity(40 + xor_size + and_size);

    // BITMAPINFOHEADER (40 bytes)
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&size.to_le_bytes());
    buf.extend_from_slice(&(size * 2).to_le_bytes()); // XOR + AND mask height
    buf.extend_from_slice(&1u16.to_le_bytes()); // planes
    buf.extend_from_slice(&32u16.to_le_bytes()); // bit count
    buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    buf.extend_from_slice(&(u32::try_from(xor_size + and_size).unwrap_or(0)).to_le_bytes());
    buf.extend_from_slice(&[0u8; 16]);

    // Bottom-up BGRA pixels matching DriveQuilt's teal geometric quilt emblem.
    let mut rgba = vec![[0u8; 4]; w * h];
    let tiles = [
        (0.09, 0.09, 0.45, 0.45, [0x14u8, 0xB8, 0xA6, 0xFF]),
        (0.55, 0.09, 0.91, 0.45, [0x14, 0xB8, 0xA6, 0xCC]),
        (0.09, 0.55, 0.45, 0.91, [0x14, 0xB8, 0xA6, 0xCC]),
        (0.55, 0.55, 0.91, 0.91, [0x0D, 0x94, 0x88, 0xAA]),
    ];
    for (fx0, fy0, fx1, fy1, col) in tiles {
        let x0 = ((w as f64) * fx0).floor() as usize;
        let y0 = ((h as f64) * fy0).floor() as usize;
        let x1 = ((w as f64) * fx1).ceil() as usize;
        let y1 = ((h as f64) * fy1).ceil() as usize;
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                let corner = (x == x0 || x + 1 == x1) && (y == y0 || y + 1 == y1) && w >= 24;
                if !corner {
                    rgba[y * w + x] = col;
                }
            }
        }
    }
    // Center emerald accent dot inside the lower-right tile.
    let dx0 = ((w as f64) * 0.65).floor() as usize;
    let dy0 = ((h as f64) * 0.65).floor() as usize;
    let dx1 = ((w as f64) * 0.81).ceil() as usize;
    let dy1 = ((h as f64) * 0.81).ceil() as usize;
    for y in dy0..dy1.min(h) {
        for x in dx0..dx1.min(w) {
            rgba[y * w + x] = [0x5E, 0xEA, 0xD4, 0xFF];
        }
    }

    for y in (0..h).rev() {
        for x in 0..w {
            let [r, g, b, a] = rgba[y * w + x];
            buf.extend_from_slice(&[b, g, r, a]);
        }
    }
    // AND mask (all 0s; alpha channel controls transparency).
    buf.resize(buf.len() + and_size, 0);
    buf
}
