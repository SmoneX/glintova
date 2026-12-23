// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows file-association registration for「设为默认播放器」.
//!
//! Windows 8+ refuses programmatic changes to a user's default handler
//! (UserChoice is hash-protected), so this registers everything a
//! well-behaved player should: a ProgID with icon + open command,
//! `OpenWithProgids` entries for every supported extension, an
//! `Applications\glintova.exe` entry, and the `Capabilities` +
//! `RegisteredApplications` pair the Settings app reads. The user then picks
//! Glintova in `ms-settings:defaultapps` (opened for them).

use std::os::windows::process::CommandExt;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};

const PROG_ID: &str = "Glintova.Media";
const APP_KEY: &str = "Glintova";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Create `root\subkey` (if needed) and set its REG_SZ value `name` to `data`.
/// `name == ""` writes the key's default value.
fn set_value(root: HKEY, subkey: &str, name: &str, data: &str) -> Result<(), String> {
    let sk = wide(subkey);
    let mut hkey = HKEY::default();
    let rc = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(sk.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if rc.0 != 0 {
        return Err(format!("RegCreateKeyExW `{subkey}` failed ({})", rc.0));
    }
    let name_w = wide(name);
    let data_w = wide(data);
    // SAFETY: REG_SZ data is the UTF-16 buffer bytes, including the NUL.
    let bytes = unsafe { std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2) };
    let rc = unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            Some(0),
            REG_SZ,
            Some(bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if rc.0 != 0 {
        return Err(format!("RegSetValueExW `{subkey}\\{name}` failed ({})", rc.0));
    }
    Ok(())
}

/// Register Glintova's ProgID, capabilities and "Open with" entries under HKCU.
pub fn register() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let exe_s = exe.to_string_lossy().into_owned();
    let icon = format!("\"{exe_s}\",0");
    let open = format!("\"{exe_s}\" \"%1\"");
    let prog = format!("Software\\Classes\\{PROG_ID}");
    let app = "Software\\Classes\\Applications\\glintova.exe";
    let cap = "Software\\Glintova\\Capabilities";

    let lang = crate::i18n::resolve(&crate::store::load_prefs().language);
    set_value(
        HKEY_CURRENT_USER,
        &prog,
        "",
        crate::i18n::tr(lang, "Glintova 媒体文件", "Glintova media file"),
    )?;
    set_value(HKEY_CURRENT_USER, &format!("{prog}\\DefaultIcon"), "", &icon)?;
    set_value(HKEY_CURRENT_USER, &format!("{prog}\\shell"), "", "open")?;
    set_value(HKEY_CURRENT_USER, &format!("{prog}\\shell\\open\\command"), "", &open)?;

    set_value(HKEY_CURRENT_USER, app, "", "Glintova")?;
    set_value(HKEY_CURRENT_USER, &format!("{app}\\shell\\open\\command"), "", &open)?;

    set_value(HKEY_CURRENT_USER, cap, "ApplicationName", "Glintova")?;
    set_value(
        HKEY_CURRENT_USER,
        cap,
        "ApplicationDescription",
        crate::i18n::tr(
            lang,
            "Glintova — 秒开、离线、空格键驱动的全能播放器",
            "Glintova — instant, offline, spacebar-driven media player",
        ),
    )?;
    set_value(HKEY_CURRENT_USER, cap, "ApplicationIcon", &icon)?;
    // Make sure the FileAssociations key exists even if the list were empty.
    set_value(HKEY_CURRENT_USER, &format!("{cap}\\FileAssociations"), "", "")?;

    for ext in crate::app::MEDIA_EXTS {
        let dot = format!(".{ext}");
        set_value(
            HKEY_CURRENT_USER,
            &format!("Software\\Classes\\{dot}\\OpenWithProgids"),
            PROG_ID,
            "",
        )?;
        set_value(HKEY_CURRENT_USER, &format!("{cap}\\FileAssociations"), &dot, PROG_ID)?;
        set_value(HKEY_CURRENT_USER, &format!("{app}\\SupportedTypes"), &dot, "")?;
    }

    set_value(
        HKEY_CURRENT_USER,
        "Software\\RegisteredApplications",
        APP_KEY,
        "Software\\Glintova\\Capabilities",
    )?;
    Ok(())
}

/// Open the Windows Settings "Default apps" page.
pub fn open_default_apps_settings() -> Result<(), String> {
    let mut cmd = std::process::Command::new("cmd.exe");
    cmd.raw_arg("/C start \"\" \"ms-settings:defaultapps\"")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}
