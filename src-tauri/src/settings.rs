//! settings.json：设置页那些开关真的落盘（D:\催更\settings.json）
//!
//! 只放「真的会用到」的项；没做的功能不在设置里摆假开关。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn on() -> bool {
    true
}

fn daily() -> String {
    "daily".into()
}

fn nine() -> String {
    "09:00".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// 启动时自动检查
    pub auto_check: bool,
    /// 包含预发布版本（默认关：0.14.2-rc.1 这类不算「有新版本」）
    pub include_prerelease: bool,
    /// GitHub Token（选填，只存本地）：查 GitHub 时带上，额度 60 → 5000 次/小时
    pub github_token: String,
    /// winget 升级时传 --silent
    pub silent_upgrade: bool,
    /// 发现新版本时弹 Windows 系统通知
    pub notify: bool,
    /// 定时检查（Windows 任务计划）
    pub schedule_on: bool,
    /// daily | weekly | monthly
    pub schedule_freq: String,
    /// weekly 用 "MON".."SUN"；monthly 用 "1".."28"；daily 空着
    pub schedule_day: String,
    /// "HH:MM"
    pub schedule_time: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_check: true,
            include_prerelease: false,
            github_token: String::new(),
            silent_upgrade: on(),
            notify: on(),
            schedule_on: false,
            schedule_freq: daily(),
            schedule_day: String::new(),
            schedule_time: nine(),
        }
    }
}

pub fn path() -> PathBuf {
    crate::sources::data_dir().join("settings.json")
}

pub fn load() -> Settings {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(s: &Settings) -> Result<(), String> {
    let dir = crate::sources::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(path(), text).map_err(|e| format!("写 settings.json 失败：{e}"))
}