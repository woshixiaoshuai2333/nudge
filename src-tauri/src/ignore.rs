//! ignore.json：用户点过「忽略」的更新（永不提醒）
//!
//! 格式：{ "ByteDance.JianyingPro": "剪映专业版", ... }（key → 显示名）
//! winget 行用包 Id 当 key；盲区行用 sources.json 的键当 key。

use std::collections::BTreeMap;
use std::path::PathBuf;

pub fn path() -> PathBuf {
    crate::sources::data_dir().join("ignore.json")
}

pub fn load() -> BTreeMap<String, String> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(map: &BTreeMap<String, String>) -> Result<(), String> {
    let dir = crate::sources::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let text = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
    std::fs::write(path(), text).map_err(|e| format!("写 ignore.json 失败：{e}"))
}

pub fn add(key: &str, name: &str) -> Result<(), String> {
    let mut m = load();
    m.insert(key.to_string(), name.to_string());
    save(&m)
}

pub fn remove(key: &str) -> Result<(), String> {
    let mut m = load();
    m.remove(key);
    save(&m)
}