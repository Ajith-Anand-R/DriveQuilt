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
    let dim = size as usize;
    let mask_stride = (dim.div_ceil(32)) * 4;
    let xor_size = dim * dim * 4;
    let and_size = mask_stride * dim;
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

    // Bottom-up BGRA pixels matching DriveQuilt's teal geometric quilt emblem (integer percentages).
    let mut rgba = vec![[0u8; 4]; dim * dim];
    let tiles: [(usize, usize, usize, usize, [u8; 4]); 4] = [
        (9, 9, 45, 45, [0x14u8, 0xB8, 0xA6, 0xFF]),
        (55, 9, 91, 45, [0x14, 0xB8, 0xA6, 0xCC]),
        (9, 55, 45, 91, [0x14, 0xB8, 0xA6, 0xCC]),
        (55, 55, 91, 91, [0x0D, 0x94, 0x88, 0xAA]),
    ];
    for (px0, py0, px1, py1, col) in tiles {
        let x0 = (dim * px0) / 100;
        let y0 = (dim * py0) / 100;
        let x1 = (dim * px1).div_ceil(100).min(dim);
        let y1 = (dim * py1).div_ceil(100).min(dim);
        for row in y0..y1 {
            for col_idx in x0..x1 {
                let corner = (col_idx == x0 || col_idx + 1 == x1)
                    && (row == y0 || row + 1 == y1)
                    && dim >= 24;
                if !corner {
                    rgba[row * dim + col_idx] = col;
                }
            }
        }
    }
    // Center emerald accent dot inside the lower-right tile.
    let dx0 = (dim * 65) / 100;
    let dy0 = (dim * 65) / 100;
    let dx1 = (dim * 81).div_ceil(100).min(dim);
    let dy1 = (dim * 81).div_ceil(100).min(dim);
    for row in dy0..dy1 {
        for col_idx in dx0..dx1 {
            rgba[row * dim + col_idx] = [0x5E, 0xEA, 0xD4, 0xFF];
        }
    }

    for row in (0..dim).rev() {
        for col_idx in 0..dim {
            let [red, green, blue, alpha] = rgba[row * dim + col_idx];
            buf.extend_from_slice(&[blue, green, red, alpha]);
        }
    }
    // AND mask (all 0s; alpha channel controls transparency).
    buf.resize(buf.len() + and_size, 0);
    buf
}
