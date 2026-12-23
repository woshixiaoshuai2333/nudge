//! 读注册表里的「卸载项」（ARP）—— winget 看不见的软件，通常都躺在这
//!
//! 扫四个根：
//!   HKLM\SOFTWARE\...\Uninstall            (64 位，整机)
//!   HKLM\SOFTWARE\WOW6432Node\...\Uninstall (32 位，整机)
//!   HKCU\SOFTWARE\...\Uninstall            (64 位，当前用户)
//!   HKCU\SOFTWARE\WOW6432Node\...\Uninstall (32 位，当前用户)

use serde::Serialize;
use winreg::enums::*;
use winreg::RegKey;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RegApp {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub location: String,
    pub uninstall: String,
    pub icon: String,
    pub update_url: String,
    pub info_url: String,
    pub hive: String,
    pub arch: String,
    pub key: String,
}

const ROOTS: [(&str, &str, &str); 4] = [
    ("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", "X64"),
    ("HKLM", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall", "X86"),
    ("HKCU", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", "X64"),
    ("HKCU", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall", "X86"),
];

fn s(sk: &RegKey, name: &str) -> String {
    sk.get_value::<String, _>(name).unwrap_or_default()
}

pub fn scan() -> Vec<RegApp> {
    let mut out = Vec::new();

    for (hive, path, arch) in ROOTS {
        let root = if hive == "HKLM" {
            RegKey::predef(HKEY_LOCAL_MACHINE)
        } else {
            RegKey::predef(HKEY_CURRENT_USER)
        };
        let Ok(uninstall) = root.open_subkey(path) else {
            continue;
        };

        for sub in uninstall.enum_keys().filter_map(Result::ok) {
            let Ok(sk) = uninstall.open_subkey(&sub) else {
                continue;
            };

            let name = s(&sk, "DisplayName");
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            // 系统组件 / 补丁不算
            if sk.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 {
                continue;
            }
            if !s(&sk, "ParentKeyName").trim().is_empty() {
                continue;
            }

            out.push(RegApp {
                name: name.to_string(),
                version: s(&sk, "DisplayVersion").trim().to_string(),
                publisher: s(&sk, "Publisher").trim().to_string(),
                location: s(&sk, "InstallLocation").trim().trim_matches('"').to_string(),
                uninstall: s(&sk, "UninstallString").trim().to_string(),
                icon: s(&sk, "DisplayIcon").trim().to_string(),
                update_url: s(&sk, "URLUpdateInfo").trim().to_string(),
                info_url: s(&sk, "URLInfoAbout").trim().to_string(),
                hive: hive.to_string(),
                arch: arch.to_string(),
                key: sub,
            });
        }
    }

    out
}