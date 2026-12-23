// SPDX-License-Identifier: GPL-3.0-or-later
//! Embeds the Glintova icon and version info into the Windows executable.
//!
//! Only runs for MSVC Windows targets with `rc.exe` available (Windows Kits);
//! other targets (Linux) build unchanged.

use std::path::{Path, PathBuf};
use std::process::Command;

/// `rc.exe` from `RC`, PATH, or the newest Windows Kits 10 SDK.
fn find_rc() -> Option<PathBuf> {
    if let Some(rc) = std::env::var_os("RC") {
        let p = PathBuf::from(rc);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(out) = Command::new("where").arg("rc.exe").output() {
        if out.status.success() {
            if let Some(line) = String::from_utf8_lossy(&out.stdout).lines().next() {
                let p = PathBuf::from(line.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let pf86 = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));
    let kits = pf86.join("Windows Kits").join("10").join("bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(kits)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions
        .iter()
        .rev()
        .map(|v| v.join("x64").join("rc.exe"))
        .find(|p| p.is_file())
}

fn rc_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/glintova.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let ico = manifest.join("../../assets/glintova.ico");
    let ico = ico.canonicalize().unwrap_or(ico);
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe not found; building without the embedded Windows icon");
        return;
    };
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let nums: Vec<u16> = version
        .split('.')
        .take(3)
        .map(|s| s.parse().unwrap_or(0))
        .collect();
    let filever = format!(
        "{},{},{},0",
        nums.first().copied().unwrap_or(0),
        nums.get(1).copied().unwrap_or(0),
        nums.get(2).copied().unwrap_or(0)
    );
    let source = format!(
        "1 ICON \"{ico}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION {filever}\n\
         PRODUCTVERSION {filever}\n\
         FILEOS 0x40004\n\
         FILETYPE 0x1\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904B0\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"Glintova\"\n\
               VALUE \"FileDescription\", \"Glintova - instant offline media preview player\"\n\
               VALUE \"FileVersion\", \"{version}\"\n\
               VALUE \"InternalName\", \"glintova\"\n\
               VALUE \"OriginalFilename\", \"glintova.exe\"\n\
               VALUE \"ProductName\", \"Glintova\"\n\
               VALUE \"ProductVersion\", \"{version}\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x0409, 1200\n\
           END\n\
         END\n",
        ico = rc_path(&ico),
    );
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let rc_file = out_dir.join("glintova.rc");
    let res_file = out_dir.join("glintova.res");
    if let Err(e) = std::fs::write(&rc_file, source) {
        println!("cargo:warning=could not write glintova.rc: {e}; building without the embedded icon");
        return;
    }
    match Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
    {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", res_file.display()),
        Ok(s) => println!("cargo:warning=rc.exe exited with {s}; building without the embedded icon"),
        Err(e) => println!("cargo:warning=could not run rc.exe: {e}; building without the embedded icon"),
    }
}
