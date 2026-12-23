mod discover;
mod icon;
mod ignore;
mod registry;
mod schedule;
mod settings;
mod sources;
mod verify;
mod version;
mod winget;

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;
use tauri::Manager;
use tauri_plugin_notification::NotificationExt;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BlindItem {
    /// sources.json 里的键（软件名）
    pub key: String,
    /// 本机版本（注册表 DisplayVersion）
    pub local: String,
    /// 最新版本（GitHub tag / Electron 清单 version）
    pub latest: String,
    /// new | latest | error | hint | unmatched
    pub status: String,
    /// github | electron-feed | winget-hint | web
    pub kind: String,
    /// 列表里显示的短说明（owner/repo、feed 短名、winget id）
    pub detail: String,
    /// 点「打开发布页」去的地址
    pub url: String,
    pub date: String,
    pub assets: Vec<sources::AssetInfo>,
    pub error: String,
    pub location: String,
    pub update_url: String,
    pub matched_name: String,
    /// 小图标（PNG data URL）；没抠到就是空串
    pub icon: String,
    /// page 来源的正则（没填就是空串）—— 来源页展示 / 编辑时用
    pub pattern: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IgnoreItem {
    pub key: String,
    pub name: String,
}

/// 「待补来源」：注册表里有、winget 没管、sources.json 也没覆盖的软件
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    /// 注册表显示名（点「用这个来源」时就拿它当 sources.json 的键）
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub location: String,
    pub update_url: String,
    /// 自动猜到的来源；null = 没猜出来，得手填
    pub guess: Option<sources::SourceDef>,
    /// 哪一招猜的：url-updateinfo | app-update.yml | url-info-about | github-search | ""
    pub via: String,
    /// high | medium | low | ""
    pub confidence: String,
    /// 小图标（PNG data URL）；没抠到就是空串
    pub icon: String,
}

/// 「已装软件」页用：注册表里扫到的每一条本地软件（winget 管的、自己装的都在）
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstalledItem {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub location: String,
    /// 小图标（PNG data URL）；没抠到就是空串
    pub icon: String,
    /// "winget" = winget 认得出、归它管；"" = 注册表里有、winget 不管
    pub managed: String,
    /// winget 列表里标着有新版时的版本号；空 = 没有更新
    pub available: String,
    pub winget_id: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub winget_ok: bool,
    pub winget_error: String,
    pub winget_total: usize,
    pub registry_total: usize,
    pub sources_error: String,
    pub upgradable: Vec<winget::WingetRow>,
    pub blind: Vec<BlindItem>,
    /// 待补来源（自动找源猜过一轮，guess 为 null 的得手填）
    pub todo: Vec<TodoItem>,
    /// 已忽略的更新（从上面两个列表里剔掉的那些）
    pub ignored: Vec<IgnoreItem>,
    /// 本机注册表里扫到的全部软件（给「已装软件」页浏览用）
    pub installed: Vec<InstalledItem>,
    /// 本机 Mister Download Manager CLI 的路径；空 = 没装
    pub mister: String,
}

/// 找本机有没有 Mister Download Manager 的 CLI（看注册表里的安装位置）
fn find_mister(reg: &[registry::RegApp]) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for a in reg {
        if a.name.to_lowercase().contains("mister download manager") && !a.location.is_empty() {
            candidates.push(Path::new(&a.location).join("misterdownloadmanager-cli.exe"));
        }
    }
    candidates.push(PathBuf::from(
        r"D:\Mister Download Manager\misterdownloadmanager-cli.exe",
    ));
    candidates.into_iter().find(|p| p.is_file())
}

/// 扫本机 + 读 sources.json + 查盲区最新版 —— 一次「检查更新」要的所有数据
async fn scan_all() -> ScanResult {
    // 1) 本地扫描（调 winget、读注册表都是阻塞操作，丢给 blocking 线程）
    let (reg, wg) = tokio::task::spawn_blocking(|| {
        let reg = registry::scan();
        let wg = winget::list();
        (reg, wg)
    })
    .await
    .unwrap_or_else(|e| (Vec::new(), Err(format!("扫描线程出错：{e}"))));

    let mut res = ScanResult {
        registry_total: reg.len(),
        mister: find_mister(&reg)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        ..Default::default()
    };

    // winget 管得到的软件名（归一化后）—— 待补来源要拿它做排除
    let mut winget_norm: HashSet<String> = HashSet::new();
    match wg {
        Ok(rows) => {
            res.winget_ok = true;
            res.winget_total = rows.len();
            // 归一化名字 → (source, available, id)：给「已装软件」页标注 winget 归属用
            let mut wmap: std::collections::HashMap<String, (String, String, String)> =
                std::collections::HashMap::new();
            for r in &rows {
                // 只有带 source（winget / msstore）的行才算「winget 管得到」；
                // winget list 里 Id 是 ARP\... / MSIX\... 的行只是它顺手扫到的注册表项，升不了
                if !r.source.is_empty() {
                    let n = sources::norm(&r.name);
                    winget_norm.insert(n.clone());
                    wmap.insert(n, (r.source.clone(), r.available.clone(), r.id.clone()));
                }
            }
            // 给 winget 可更新行也补上小图标：软件名归一化后去注册表记录里找同名的那条
            let mut ups: Vec<winget::WingetRow> = rows
                .iter()
                .filter(|r| !r.available.is_empty())
                .cloned()
                .collect();
            for r in &mut ups {
                let n = sources::norm(&r.name);
                if let Some(a) = reg.iter().find(|a| sources::norm(&a.name) == n) {
                    r.icon = icon::for_app(a);
                }
            }
            res.upgradable = ups;

            // 已装软件总览：注册表里扫到的每一条（同名去重）+ winget 归属 / 有没有新版
            let mut seen: HashSet<String> = HashSet::new();
            let mut inst: Vec<InstalledItem> = Vec::new();
            for a in &reg {
                let n = sources::norm(&a.name);
                if n.is_empty() || !seen.insert(n.clone()) {
                    continue;
                }
                let (managed, available, winget_id) = match wmap.get(&n) {
                    Some((_, avail, id)) => ("winget".to_string(), avail.clone(), id.clone()),
                    None => (String::new(), String::new(), String::new()),
                };
                inst.push(InstalledItem {
                    name: a.name.clone(),
                    version: a.version.clone(),
                    publisher: a.publisher.clone(),
                    location: a.location.clone(),
                    icon: icon::for_app(a),
                    managed,
                    available,
                    winget_id,
                });
            }
            inst.sort_by(|x, y| x.name.to_lowercase().cmp(&y.name.to_lowercase()));
            res.installed = inst;
        }
        Err(e) => {
            res.winget_ok = false;
            res.winget_error = e;
        }
    }

    // 2) 读 sources.json
    let defs = match sources::load() {
        Ok(d) => d,
        Err(e) => {
            res.sources_error = e;
            Default::default()
        }
    };

    // 设置（settings.json）：GitHub Token / 包含预发布版本 等
    let st = settings::load();

    // 3) 盲区逐个查最新版（并发）
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent(concat!("nudge/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let mut jobs = Vec::new();
    for (key, def) in &defs {
        let local = sources::match_local(key, &reg);
        jobs.push((key.clone(), def.clone(), local));
    }

    let outcomes = futures::future::join_all(jobs.iter().map(|(_, def, _)| {
        let client = client.clone();
        let def = def.clone();
        let token = st.github_token.clone();
        async move { sources::check(&client, def, &token).await }
    }))
    .await;

    // sources.json 覆盖到了哪些本机软件（归一化名字）
    let mut covered_src: HashSet<String> = HashSet::new();

    for ((key, def, local), mut out) in jobs.into_iter().zip(outcomes) {
        let local_ver = local.as_ref().map(|a| a.version.clone()).unwrap_or_default();
        let kind = def.kind().to_string();

        let status = if kind == "winget-hint" {
            // winget 源里已经有这个包：不查，只提示「转 winget」
            if out.latest.is_empty() {
                out.latest = local_ver.clone();
            }
            "hint"
        } else if !out.error.is_empty() {
            "error"
        } else if local_ver.is_empty() {
            "unmatched"
        } else if out.latest.is_empty() {
            "unknown"
        } else if version::is_newer(&out.latest, &local_ver) {
            // 设置里没开「包含预发布版本」时，0.14.2-rc.1 这类不算「有新版本」
            if !st.include_prerelease && version::has_prerelease(&out.latest) {
                "latest"
            } else {
                "new"
            }
        } else {
            "latest"
        };

        let url = if out.page_url.is_empty() {
            def.page_url()
        } else {
            out.page_url.clone()
        };

        if let Some(l) = local.as_ref() {
            covered_src.insert(sources::norm(&l.name));
        }

        res.blind.push(BlindItem {
            key,
            local: local_ver,
            latest: out.latest,
            status: status.to_string(),
            kind,
            detail: def.detail(),
            url,
            date: out.date,
            assets: out.assets,
            error: out.error,
            location: local.as_ref().map(|a| a.location.clone()).unwrap_or_default(),
            update_url: local
                .as_ref()
                .map(|a| a.update_url.clone())
                .unwrap_or_default(),
            matched_name: local.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
            icon: local.as_ref().map(icon::for_app).unwrap_or_default(),
            pattern: sources::pattern_of(&def),
        });
    }

    // 3.5) 待补来源：注册表里有、winget 没管、sources.json 也没覆盖的软件 → 自动找源猜一猜
    //      顺序：URLUpdateInfo（GitHub 直认）→ app-update.yml → URLUpdateInfo 其它 → URLInfoAbout → GitHub 搜
    if res.winget_ok {
        let mut seen: HashSet<String> = HashSet::new();
        let mut raw: Vec<&registry::RegApp> = Vec::new();
        for a in &reg {
            let n = sources::norm(&a.name);
            if n.is_empty() || !seen.insert(n.clone()) {
                continue;
            }
            if winget_norm.contains(&n) || covered_src.contains(&n) {
                continue;
            }
            if discover::is_noise(&a.name) {
                continue;
            }
            // 没版本号的是 Steam 游戏之类的残项；Steam 自己管更新，不算待补
            if a.version.trim().is_empty() || a.uninstall.to_lowercase().contains("steam://") {
                continue;
            }
            raw.push(a);
        }

        // GitHub 搜索 API 未登录限额 10 次/分钟：一次检查最多搜 4 个
        let mut gh_budget = 4usize;
        for a in raw {
            let mut item = TodoItem {
                name: a.name.clone(),
                version: a.version.clone(),
                publisher: a.publisher.clone(),
                location: a.location.clone(),
                update_url: a.update_url.clone(),
                icon: icon::for_app(a),
                ..Default::default()
            };

            let from_uui = discover::from_update_url(&a.update_url);
            let from_yml = discover::from_app_update_yml(&a.location);

            if let Some(def) = from_uui.as_ref() {
                if matches!(def, sources::SourceDef::Github { .. }) {
                    item.guess = Some(def.clone());
                    item.via = "url-updateinfo".into();
                    item.confidence = "high".into();
                }
            }
            if item.guess.is_none() {
                if let Some(def) = from_yml {
                    item.guess = Some(def);
                    item.via = "app-update.yml".into();
                    item.confidence = "high".into();
                } else if let Some(def) = from_uui {
                    item.confidence = if matches!(def, sources::SourceDef::ElectronFeed { .. }) {
                        "medium".into()
                    } else {
                        "low".into()
                    };
                    item.via = "url-updateinfo".into();
                    item.guess = Some(def);
                } else if let Some(def) = discover::from_update_url(&a.info_url) {
                    item.via = "url-info-about".into();
                    item.confidence = "low".into();
                    item.guess = Some(def);
                }
            }
            if item.guess.is_none() && gh_budget > 0 {
                gh_budget -= 1;
                if let Some(repo) = discover::github_search(&client, &a.name, &st.github_token).await {
                    item.guess = Some(sources::SourceDef::Github { repo });
                    item.via = "github-search".into();
                    item.confidence = "medium".into();
                }
            }

            res.todo.push(item);
        }

        // 猜到的排前面（high → medium → low），没猜到的排后面
        let rank = |c: &str| match c {
            "high" => 0,
            "medium" => 1,
            "low" => 2,
            _ => 3,
        };
        res.todo
            .sort_by(|a, b| rank(&a.confidence).cmp(&rank(&b.confidence)).then_with(|| a.name.cmp(&b.name)));
    }

    // 4) 忽略名单：从列表里剔掉，并把名单带给设置页
    let ign = ignore::load();
    res.upgradable.retain(|r| !ign.contains_key(&r.id));
    res.blind.retain(|b| !ign.contains_key(&b.key));
    res.todo.retain(|t| !ign.contains_key(&t.name));
    res.ignored = ign
        .iter()
        .map(|(k, v)| IgnoreItem {
            key: k.clone(),
            name: v.clone(),
        })
        .collect();

    res
}

/// 把这次扫描存一份（last_scan.json）：定时检查（--check）跑完，下次开界面直接能看到上次结果
fn save_last_scan(res: &ScanResult) {
    if !res.winget_ok {
        return;
    }
    let dir = sources::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let at = stamp();
    let hhmm = format!("{}:{}", &at[9..11], &at[11..13]);
    if let Ok(v) = serde_json::to_value(res) {
        let body = serde_json::json!({ "at": hhmm, "scan": v }).to_string();
        let _ = std::fs::write(dir.join("last_scan.json"), body);
    }
}

/// 界面启动时先拿上次的结果（还没查过 → null）
#[tauri::command]
fn get_last_scan() -> serde_json::Value {
    std::fs::read_to_string(sources::data_dir().join("last_scan.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .unwrap_or(serde_json::Value::Null)
}

/// 通知文案 + 去重指纹（winget 可更新 + 盲区有新版本 都算）；没东西可报 → None
fn notify_content(res: &ScanResult) -> Option<(String, String, String)> {
    let wg = res.upgradable.len();
    let blind: Vec<&BlindItem> = res.blind.iter().filter(|b| b.status == "new").collect();
    if wg == 0 && blind.is_empty() {
        return None;
    }

    let mut a: Vec<String> = res
        .upgradable
        .iter()
        .map(|r| format!("{}@{}", r.id, r.available))
        .collect();
    a.sort();
    let mut b: Vec<String> = blind
        .iter()
        .map(|x| format!("{}@{}", x.key, x.latest))
        .collect();
    b.sort();
    let fp = format!("wg[{}]|bl[{}]", a.join(","), b.join(","));

    let mut segs: Vec<String> = Vec::new();
    if wg > 0 {
        segs.push(format!("winget {wg} 个可更新"));
    }
    if !blind.is_empty() {
        let names: Vec<&str> = blind.iter().take(3).map(|x| x.key.as_str()).collect();
        let more = if blind.len() > 3 {
            format!(" 等 {} 个", blind.len())
        } else {
            String::new()
        };
        segs.push(format!(
            "盲区 {} 个有新版本：{}{}",
            blind.len(),
            names.join("、"),
            more
        ));
    }
    Some(("催更 · 发现更新".to_string(), segs.join("；"), fp))
}

/// 有新东西才弹系统通知；同一批版本只提醒一次（记在 notified.json）
fn maybe_notify(app: &tauri::AppHandle, res: &ScanResult) {
    if !settings::load().notify {
        return;
    }
    let Some((title, body, fp)) = notify_content(res) else {
        return;
    };
    let p = sources::data_dir().join("notified.json");
    let old = std::fs::read_to_string(&p)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("last").and_then(|x| x.as_str()).map(|s| s.to_string()))
        .unwrap_or_default();
    if old == fp {
        return;
    }
    let _ = app.notification().builder().title(&title).body(&body).show();
    let _ = std::fs::write(&p, serde_json::json!({ "last": fp }).to_string());
}

/// 界面点「检查更新」：扫一遍 → 存缓存 → 有新版本就弹通知（和定时检查共用一套）
#[tauri::command]
async fn refresh(app: tauri::AppHandle) -> ScanResult {
    let res = scan_all().await;
    save_last_scan(&res);
    maybe_notify(&app, &res);
    res
}

/// 按 settings 里 schedule* 的配置登记 / 删掉 Windows 任务计划；返回给人看的一句话
/// （可能要弹 UAC，所以丢到 blocking 线程里等，别卡界面）
#[tauri::command]
async fn apply_schedule() -> Result<String, String> {
    tokio::task::spawn_blocking(|| {
        let st = settings::load();
        if st.schedule_on {
            schedule::apply(&st)
        } else {
            schedule::clear()?;
            Ok("已关闭定时检查".into())
        }
    })
    .await
    .unwrap_or_else(|e| Err(format!("任务计划线程出错：{e}")))
}

#[tauri::command]
fn ignore_item(key: String, name: String) -> Result<(), String> {
    ignore::add(&key, &name)
}

#[tauri::command]
fn unignore_item(key: String) -> Result<(), String> {
    ignore::remove(&key)
}

/// 把一条来源写进 sources.json（「用这个来源」）
#[tauri::command]
fn add_source(key: String, def: serde_json::Value) -> Result<(), String> {
    let def: sources::SourceDef =
        serde_json::from_value(def).map_err(|e| format!("来源格式不对：{e}"))?;
    sources::add_entry(&key, def)
}

/// 删掉 sources.json 里的一条来源（来源页「删」）
#[tauri::command]
fn remove_source(key: String) -> Result<(), String> {
    sources::remove_entry(&key)
}

/// 导入 sources.json（来源页「导入」）：文本来自前端选的文件，同名覆盖合并
#[tauri::command]
fn import_sources(text: String) -> Result<usize, String> {
    sources::merge_text(&text)
}

#[tauri::command]
fn get_settings() -> settings::Settings {
    settings::load()
}

#[tauri::command]
fn save_settings(s: settings::Settings) -> Result<(), String> {
    settings::save(&s)
}

/// 备份 / 导出 sources.json：在数据目录里留一份带时间戳的副本，返回路径
#[tauri::command]
fn export_sources() -> Result<String, String> {
    let dir = sources::data_dir();
    let text = std::fs::read_to_string(dir.join("sources.json"))
        .map_err(|e| format!("读不到 sources.json：{e}"))?;
    let dest = dir.join(format!("sources.backup.{}.json", stamp()));
    std::fs::write(&dest, text).map_err(|e| format!("写备份失败：{e}"))?;
    Ok(dest.to_string_lossy().to_string())
}

/// 在资源管理器里打开数据目录（D:\催更）
#[tauri::command]
fn open_data_dir() {
    let dir = sources::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = Command::new("explorer").arg(&dir).spawn();
}

/// 本地时间 YYYYMMDD-HHMM（按 UTC+8 粗算，够文件名用）
fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
        + 8 * 3600;
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}", rem / 3600, (rem % 3600) / 60)
}

/// 1970-01-01 起的天数 → (年, 月, 日)（Howard Hinnant 的 civil_from_days 算法）
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

#[cfg(test)]
mod stamp_tests {
    use super::civil_from_days;

    #[test]
    fn civil_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19723), (2024, 1, 1));
        assert_eq!(civil_from_days(20809), (2026, 12, 22));
    }
}

/// 升级一个 winget 包（真跑 `winget upgrade`，静默与否看设置）
#[tauri::command]
async fn upgrade(id: String) -> winget::UpgradeOutcome {
    let silent = settings::load().silent_upgrade;
    let id2 = id.clone();
    tokio::task::spawn_blocking(move || winget::upgrade(&id2, silent))
        .await
        .unwrap_or_else(|e| winget::UpgradeOutcome {
            id,
            ok: false,
            code: -1,
            output: format!("升级线程出错：{e}"),
            verified: false,
        })
}

/* =====================================================================
   下载盲区安装包
   ===================================================================== */

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadProgress {
    name: String,
    got: u64,
    total: u64,
    /// bytes/s，不知道就 0
    speed: u64,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct DownloadOutcome {
    ok: bool,
    cancelled: bool,
    path: String,
    message: String,
    /// "mister" | "builtin"
    via: String,
}

/// 下载完再带上的校验结果（不改 DownloadOutcome 里那一堆字面量，直接扁平拼出去）
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct DownloadResult {
    #[serde(flatten)]
    out: DownloadOutcome,
    /// "ok" | "mismatch" | "none"（没摘要）| "error"（读文件出错）| ""
    verify: String,
    expected: String,
    actual: String,
}

fn cancel_set() -> &'static Mutex<HashSet<String>> {
    static S: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashSet::new()))
}

fn mister_pids() -> &'static Mutex<HashMap<String, u32>> {
    static S: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_cancelled(name: &str) -> bool {
    cancel_set()
        .lock()
        .map(|s| s.contains(name))
        .unwrap_or(false)
}

/// 取消某个正在进行的下载（内置下载靠标记位；Mister 下载顺手把进程杀掉）
#[tauri::command]
fn cancel_download(name: String) {
    if let Ok(mut s) = cancel_set().lock() {
        s.insert(name.clone());
    }
    if let Ok(m) = mister_pids().lock() {
        if let Some(pid) = m.get(&name) {
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .output();
        }
    }
}

fn friendly_req_err(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "连接超时".into()
    } else if e.is_connect() {
        "连不上服务器（网络问题）".into()
    } else if e.is_body() || e.is_decode() {
        "下载中断（连接被断开）".into()
    } else if e.is_request() {
        "请求发送失败（网络问题？）".into()
    } else {
        format!("下载失败：{e}")
    }
}

fn friendly_io_err(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        TimedOut => "连接超时".into(),
        ConnectionReset | ConnectionAborted | UnexpectedEof | BrokenPipe => {
            "下载中断（连接被断开）".into()
        }
        _ => format!("下载失败：{e}"),
    }
}

/// 走 Mister Download Manager 的 CLI（多连接 + 它自己的续传），读它的 --json 进度
fn download_with_mister(
    app: &tauri::AppHandle,
    cli: &Path,
    url: &str,
    target: &Path,
    name: &str,
) -> DownloadOutcome {
    // 上次下到一半会留下 <目标>.mdm.json 状态文件：这时走 `resume` 真续传；
    // 没有状态文件才是全新下载（`get`）。
    let state = {
        let mut p = target.as_os_str().to_os_string();
        p.push(".mdm.json");
        PathBuf::from(p)
    };
    let mut cmd = Command::new(cli);
    if state.exists() {
        cmd.args(["--json", "resume"]).arg(&state);
    } else {
        cmd.args(["--json", "get", url, "-o"]).arg(target);
    }

    let mut child = match cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return DownloadOutcome {
                ok: false,
                cancelled: false,
                path: String::new(),
                message: format!("启动 Mister 失败：{e}"),
                via: "mister".into(),
            }
        }
    };

    if let Ok(mut m) = mister_pids().lock() {
        m.insert(name.to_string(), child.id());
    }

    let mut done_ok = false;
    let mut last_err = String::new();

    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            match v.get("event").and_then(|x| x.as_str()).unwrap_or("") {
                "progress" => {
                    let got = v.get("downloaded").and_then(|x| x.as_u64()).unwrap_or(0);
                    let total = v.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
                    let speed = v.get("speed").and_then(|x| x.as_u64()).unwrap_or(0);
                    let _ = app.emit(
                        "download-progress",
                        DownloadProgress {
                            name: name.to_string(),
                            got,
                            total,
                            speed,
                        },
                    );
                }
                "done" => done_ok = true,
                "error" => {
                    last_err = v
                        .get("message")
                        .and_then(|x| x.as_str())
                        .unwrap_or("未知错误")
                        .to_string();
                }
                _ => {}
            }
        }
    }

    let status = child.wait();
    if let Ok(mut m) = mister_pids().lock() {
        m.remove(name);
    }

    if is_cancelled(name) {
        return DownloadOutcome {
            ok: false,
            cancelled: true,
            path: String::new(),
            message: "已取消".into(),
            via: "mister".into(),
        };
    }

    if done_ok {
        return DownloadOutcome {
            ok: true,
            cancelled: false,
            path: target.to_string_lossy().to_string(),
            message: String::new(),
            via: "mister".into(),
        };
    }

    let code = status.map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
    DownloadOutcome {
        ok: false,
        cancelled: false,
        path: String::new(),
        message: if last_err.is_empty() {
            format!("Mister 退出码 {code}（网络断了？）")
        } else {
            last_err
        },
        via: "mister".into(),
    }
}

/// 内置下载：单连接，但支持 `.part` 断点续传 + 取消 + 人话报错
fn download_builtin(
    app: &tauri::AppHandle,
    url: &str,
    target: &Path,
    name: &str,
) -> DownloadOutcome {
    let part = {
        let mut p = target.as_os_str().to_os_string();
        p.push(".part");
        PathBuf::from(p)
    };
    let mut exist = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

    let client = match reqwest::blocking::Client::builder()
        .user_agent(concat!("nudge/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return DownloadOutcome {
                ok: false,
                cancelled: false,
                path: String::new(),
                message: format!("HTTP 客户端出错：{e}"),
                via: "builtin".into(),
            }
        }
    };

    let mut req = client.get(url);
    if exist > 0 {
        req = req.header("Range", format!("bytes={exist}-"));
    }

    let mut resp = match req.send() {
        Ok(r) => r,
        Err(e) => {
            return DownloadOutcome {
                ok: false,
                cancelled: false,
                path: String::new(),
                message: friendly_req_err(&e),
                via: "builtin".into(),
            }
        }
    };

    let status = resp.status();
    let mut got: u64;
    let mut file: std::fs::File;

    if exist > 0 && status.as_u16() == 206 {
        // 服务器答应续传：从已有长度后面接着写
        got = exist;
        file = match std::fs::OpenOptions::new().append(true).open(&part) {
            Ok(f) => f,
            Err(e) => {
                return DownloadOutcome {
                    ok: false,
                    cancelled: false,
                    path: String::new(),
                    message: format!("打开 .part 失败：{e}"),
                    via: "builtin".into(),
                }
            }
        };
    } else if status.is_success() {
        // 200：从头来（新下载，或服务器不支持续传 → 之前的 .part 丢弃）
        exist = 0;
        got = 0;
        file = match std::fs::File::create(&part) {
            Ok(f) => f,
            Err(e) => {
                return DownloadOutcome {
                    ok: false,
                    cancelled: false,
                    path: String::new(),
                    message: format!("写文件失败：{e}"),
                    via: "builtin".into(),
                }
            }
        };
    } else {
        return DownloadOutcome {
            ok: false,
            cancelled: false,
            path: String::new(),
            message: format!("HTTP {}", status.as_u16()),
            via: "builtin".into(),
        };
    }

    let total = if exist > 0 && status.as_u16() == 206 {
        resp.content_length().map(|n| n + exist).unwrap_or(0)
    } else {
        resp.content_length().unwrap_or(0)
    };

    let mut last_emit = got;
    let mut last_t = std::time::Instant::now();
    let mut last_bytes = got;
    let mut buf = [0u8; 64 * 1024];

    loop {
        if is_cancelled(name) {
            return DownloadOutcome {
                ok: false,
                cancelled: true,
                path: String::new(),
                message: "已取消（已下载部分已保留，可继续下载）".into(),
                via: "builtin".into(),
            };
        }
        match resp.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if file.write_all(&buf[..n]).is_err() {
                    return DownloadOutcome {
                        ok: false,
                        cancelled: false,
                        path: String::new(),
                        message: "写文件失败（磁盘可能满了）".into(),
                        via: "builtin".into(),
                    };
                }
                got += n as u64;
                if got - last_emit >= 256 * 1024 || (total > 0 && got == total) {
                    let now = std::time::Instant::now();
                    let dt = now.duration_since(last_t).as_secs_f64().max(0.001);
                    let speed = ((got - last_bytes) as f64 / dt) as u64;
                    last_emit = got;
                    last_t = now;
                    last_bytes = got;
                    let _ = app.emit(
                        "download-progress",
                        DownloadProgress {
                            name: name.to_string(),
                            got,
                            total,
                            speed,
                        },
                    );
                }
            }
            Err(e) => {
                return DownloadOutcome {
                    ok: false,
                    cancelled: false,
                    path: String::new(),
                    message: friendly_io_err(&e),
                    via: "builtin".into(),
                }
            }
        }
    }

    // 下完了：.part → 正式文件名
    if std::fs::rename(&part, target).is_err() {
        let _ = std::fs::remove_file(target);
        if std::fs::rename(&part, target).is_err() {
            return DownloadOutcome {
                ok: false,
                cancelled: false,
                path: String::new(),
                message: "重命名失败".into(),
                via: "builtin".into(),
            };
        }
    }

    DownloadOutcome {
        ok: true,
        cancelled: false,
        path: target.to_string_lossy().to_string(),
        message: String::new(),
        via: "builtin".into(),
    }
}

/// 下载盲区安装包到 D:\催更\downloads\。mister 非空 → 走 Mister CLI，否则内置下载。
/// 下完后如果 digest 非空（"sha256:…" / "sha512:…"）就顺手校验一遍。
#[tauri::command]
async fn download_asset(
    app: tauri::AppHandle,
    url: String,
    name: String,
    mister: String,
    digest: String,
) -> DownloadResult {
    if let Ok(mut s) = cancel_set().lock() {
        s.remove(&name);
    }

    let safe: String = name
        .chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let dir = sources::data_dir().join("downloads");

    let res = tokio::task::spawn_blocking(move || {
        let _ = std::fs::create_dir_all(&dir);
        let target = dir.join(&safe);

        if !mister.is_empty() {
            let cli = PathBuf::from(&mister);
            if cli.is_file() {
                return download_with_mister(&app, &cli, &url, &target, &safe);
            }
        }
        download_builtin(&app, &url, &target, &safe)
    })
    .await;

    let out = res.unwrap_or_else(|e| DownloadOutcome {
        ok: false,
        cancelled: false,
        path: String::new(),
        message: format!("下载线程出错：{e}"),
        via: String::new(),
    });

    let mut verify = String::new();
    let mut expected = String::new();
    let mut actual = String::new();
    if out.ok {
        if digest.trim().is_empty() {
            verify = "none".into();
        } else {
            let path = PathBuf::from(&out.path);
            let d = digest.clone();
            match tokio::task::spawn_blocking(move || verify::check(&path, &d)).await {
                Ok((v, e, a)) => {
                    verify = v;
                    expected = e;
                    actual = a;
                }
                Err(_) => verify = "error".into(),
            }
        }
    }

    DownloadResult {
        out,
        verify,
        expected,
        actual,
    }
}

/// 在资源管理器里选中刚下载的文件
#[tauri::command]
fn reveal(path: String) {
    let _ = std::process::Command::new("explorer")
        .arg("/select,")
        .arg(&path)
        .spawn();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            if std::env::args().any(|a| a == "--check") {
                // 定时检查模式：窗口不显示（tauri.conf.json 里 visible:false），查完弹通知就退出
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let res = scan_all().await;
                    save_last_scan(&res);
                    maybe_notify(&handle, &res);
                    handle.exit(0);
                });
            } else {
                // 普通启动：窗口默认隐藏（为了让 --check 不闪窗），这里再显示出来
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            refresh,
            get_last_scan,
            apply_schedule,
            ignore_item,
            unignore_item,
            add_source,
            remove_source,
            import_sources,
            export_sources,
            open_data_dir,
            get_settings,
            save_settings,
            upgrade,
            download_asset,
            cancel_download,
            reveal
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}