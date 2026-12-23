//! sources.json：用户自己维护的那份「盲区更新源」
//!
//! 每条 = 一个软件 → 去哪查新版，几种写法：
//!   { "type": "github", "repo": "owner/repo" }
//!   { "type": "electron-feed", "url": "https://.../latest.yml" }
//!   { "type": "winget-hint", "id": "Publisher.App" }
//!   { "type": "page", "url": "https://..." }   （普通网页 / 下载直链：抓页面里能读到的版本号）
//!   { "type": "web", "url": "https://..." }    （只放链接，点开自己看）

use crate::registry::RegApp;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum SourceDef {
    Github { repo: String },
    ElectronFeed { url: String },
    WingetHint { id: String },
    /// 普通网页或下载直链：请求它（跟着跳转走），从页面文本 / 最终地址里读版本号。
    /// `pattern` 是可选的正则（第 1 个捕获组 = 版本号），不写就用内置规则（`Version 5.5.1.104` 这种）。
    Page {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pattern: Option<String>,
    },
    Web { url: String },
    /// 安装包下载直链：把 exe 下回来读它文件属性里的「产品版本（ProductVersion）」当最新版。
    /// 适合官网只给下载直链、页面和链接里都读不到版本号的驱动/工具（比如狼途 L19）。
    Exe { url: String },
}

pub fn data_dir() -> PathBuf {
    // 开发/调试时可以用 NUDGE_DATA_DIR 把数据目录指到别处（默认 D:\催更）
    if let Ok(d) = std::env::var("NUDGE_DATA_DIR") {
        if !d.trim().is_empty() {
            return PathBuf::from(d);
        }
    }
    PathBuf::from(r"D:\催更")
}

pub fn load() -> Result<BTreeMap<String, SourceDef>, String> {
    let path = data_dir().join("sources.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("读不到 {}：{e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("sources.json 格式不对：{e}"))
}

fn read_map() -> Result<BTreeMap<String, SourceDef>, String> {
    let path = data_dir().join("sources.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".to_string());
    serde_json::from_str(&text).map_err(|e| format!("sources.json 格式不对：{e}"))
}

/// 写回 sources.json：一条写一行，`type` 排头，和手写的长得差不多
fn write_map(map: &BTreeMap<String, SourceDef>) -> Result<(), String> {
    let path = data_dir().join("sources.json");
    let mut out = String::from("{\n");
    let total = map.len();
    for (i, (k, d)) in map.iter().enumerate() {
        out.push_str("  ");
        out.push_str(&serde_json::to_string(k).map_err(|e| e.to_string())?);
        out.push_str(": ");
        out.push_str(&def_inline(d));
        if i + 1 < total {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("}\n");

    std::fs::create_dir_all(data_dir()).map_err(|e| format!("建数据目录失败：{e}"))?;
    std::fs::write(&path, out).map_err(|e| format!("写 sources.json 失败：{e}"))
}

/// 往 sources.json 里加（或覆盖）一条来源：自动找源「用这个来源」就调它
pub fn add_entry(key: &str, def: SourceDef) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("软件名不能为空".into());
    }
    let mut map = read_map()?;
    map.insert(key.to_string(), def);
    write_map(&map)
}

/// 从 sources.json 里删掉一条来源（来源页的「删」）
pub fn remove_entry(key: &str) -> Result<(), String> {
    let mut map = read_map()?;
    if map.remove(key).is_none() {
        return Err(format!("sources.json 里没有「{key}」这条"));
    }
    write_map(&map)
}

/// 把一段 sources.json 文本合并进来（来源页的「导入」）：已有的同名条目会被覆盖，没提到的不动。
/// 返回合并进来的条数。
pub fn merge_text(text: &str) -> Result<usize, String> {
    let incoming: BTreeMap<String, SourceDef> =
        serde_json::from_str(text.trim()).map_err(|e| format!("不是合法的 sources.json：{e}"))?;
    if incoming.is_empty() {
        return Err("文件里一条来源都没有".into());
    }
    let mut map = read_map()?;
    let n = incoming.len();
    for (k, v) in incoming {
        map.insert(k, v);
    }
    write_map(&map)?;
    Ok(n)
}

/// 记录一个来源的 pattern（没填就是空串）——给界面展示 / 导出用
pub fn pattern_of(def: &SourceDef) -> String {
    match def {
        SourceDef::Page { pattern, .. } => pattern.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

/// 一条来源写成单行 JSON（固定 `type` 在前的字段顺序）
fn def_inline(def: &SourceDef) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string());
    match def {
        SourceDef::Github { repo } => format!(r#"{{"type":"github","repo":{}}}"#, q(repo)),
        SourceDef::ElectronFeed { url } => {
            format!(r#"{{"type":"electron-feed","url":{}}}"#, q(url))
        }
        SourceDef::WingetHint { id } => format!(r#"{{"type":"winget-hint","id":{}}}"#, q(id)),
        SourceDef::Page { url, pattern } => match pattern {
            Some(p) => format!(r#"{{"type":"page","url":{},"pattern":{}}}"#, q(url), q(p)),
            None => format!(r#"{{"type":"page","url":{}}}"#, q(url)),
        },
        SourceDef::Web { url } => format!(r#"{{"type":"web","url":{}}}"#, q(url)),
        SourceDef::Exe { url } => format!(r#"{{"type":"exe","url":{}}}"#, q(url)),
    }
}

impl SourceDef {
    pub fn kind(&self) -> &'static str {
        match self {
            SourceDef::Github { .. } => "github",
            SourceDef::ElectronFeed { .. } => "electron-feed",
            SourceDef::WingetHint { .. } => "winget-hint",
            SourceDef::Page { .. } => "page",
            SourceDef::Web { .. } => "web",
            SourceDef::Exe { .. } => "exe",
        }
    }

    /// 列表里显示在名字后面的短说明
    pub fn detail(&self) -> String {
        match self {
            SourceDef::Github { repo } => repo.clone(),
            SourceDef::WingetHint { id } => id.clone(),
            SourceDef::ElectronFeed { url }
            | SourceDef::Page { url, .. }
            | SourceDef::Web { url } => short_feed(url),
            SourceDef::Exe { url } => exe_detail(url),
        }
    }

    /// 用户点「打开发布页」去的地址
    pub fn page_url(&self) -> String {
        match self {
            SourceDef::Github { repo } => format!("https://github.com/{repo}/releases/latest"),
            SourceDef::ElectronFeed { url } => url.clone(),
            SourceDef::Page { url, .. } => url.clone(),
            SourceDef::Web { url } => url.clone(),
            SourceDef::Exe { url } => url.clone(),
            SourceDef::WingetHint { .. } => String::new(),
        }
    }
}

/// "https://static.openxlab.org.cn/releases/inkstone/win/prod/latest.yml"
/// → "openxlab · prod/latest.yml"
fn short_feed(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let (host, path) = match rest.split_once('/') {
        Some((h, p)) => (h, p),
        None => (rest, ""),
    };
    let host_parts: Vec<&str> = host.split('.').collect();
    let name = if host_parts.len() >= 2 {
        host_parts[1]
    } else {
        host
    };
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let tail = if segs.len() >= 2 {
        segs[segs.len() - 2..].join("/")
    } else {
        segs.join("/")
    };
    if tail.is_empty() {
        name.to_string()
    } else {
        format!("{name} · {tail}")
    }
}

/// exe 来源的短说明：「域名 · 安装包文件名」
/// 文件名藏在 URL 的 `key=...%2F...exe` 这种参数里也会解出来，并去掉前面的哈希前缀
fn exe_detail(url: &str) -> String {
    let host = url
        .split("://")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_string();

    let from_path = pct_decode(
        url.split('?')
            .next()
            .unwrap_or(url)
            .rsplit('/')
            .next()
            .unwrap_or(""),
    );
    let from_key = url
        .split('?')
        .nth(1)
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("key=")))
        .map(pct_decode)
        .and_then(|k| k.rsplit('/').next().map(|s| s.to_string()))
        .unwrap_or_default();

    let mut file = if from_key.contains('.') { from_key } else { from_path };
    // 去掉「12位十六进制哈希_」这种前缀：7826e4f8ab5a_L98通用驱动.exe → L98通用驱动.exe
    if let Some((pre, rest)) = file.split_once('_') {
        if pre.len() >= 8 && pre.chars().all(|c| c.is_ascii_hexdigit()) && rest.contains('.') {
            file = rest.to_string();
        }
    }

    if file.is_empty() || !file.contains('.') {
        if host.is_empty() { short_feed(url) } else { host }
    } else if host.is_empty() {
        file
    } else {
        format!("{host} · {file}")
    }
}

/// 归一化：只留字母数字（含中文），全小写 —— 这样「（」「(」「：」「:」这些全角半角差异不算数
pub fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

/// 按 sources.json 的键（软件名）去注册表里找对应的安装项。
/// 例："群聊月报机" → "群聊月报机(完整版) 1.1.6"；"PixPin" → "PixPin 版本 3.7.4.8"。
pub fn match_local(key: &str, apps: &[RegApp]) -> Option<RegApp> {
    let k = norm(key);
    if k.is_empty() {
        return None;
    }

    // (分数, 名字长度)；分数越大越像，同分选名字短的
    let mut best: Option<(u8, usize, &RegApp)> = None;
    for a in apps {
        let n = norm(&a.name);
        let score = if n == k {
            3
        } else if n.starts_with(&k) {
            2
        } else if k.starts_with(&n) && n.len() >= 3 {
            1
        } else {
            continue;
        };
        let better = match &best {
            None => true,
            Some((bs, bl, _)) => score > *bs || (score == *bs && a.name.len() < *bl),
        };
        if better {
            best = Some((score, a.name.len(), a));
        }
    }
    best.map(|(_, _, a)| a.clone())
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetInfo {
    pub name: String,
    pub size: u64,
    pub url: String,
    /// 校验摘要："sha256:十六进制" / "sha512:十六进制"；空串 = 这个来源没给摘要
    pub digest: String,
}

#[derive(Debug, Clone, Default)]
pub struct CheckOutcome {
    pub latest: String,
    pub date: String,
    pub assets: Vec<AssetInfo>,
    pub page_url: String,
    pub error: String,
}

#[derive(Debug, Deserialize, Default)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize, Default)]
struct GhAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    browser_download_url: String,
    /// GitHub 算好的摘要："sha256:…"（老资产 / 私有仓库可能没有）
    #[serde(default)]
    digest: Option<String>,
}

/// Electron 更新清单（latest.yml / stable.yml）里我们关心的字段
#[derive(Debug, Default)]
struct FeedInfo {
    version: String,
    date: String,
    path: String,
    size: u64,
    /// electron-builder 的 sha512 是 base64 的
    sha512_b64: String,
}

/// 解析 electron-builder 的 yml：只认这几行（容忍 `>-` / `|` 这种「值在下一行」的写法）
fn parse_feed(text: &str) -> FeedInfo {
    let lines: Vec<&str> = text.lines().collect();
    let val_at = |i: usize, rest: &str| -> String {
        let v = rest.trim();
        if v == ">-" || v == ">" || v == "|-" || v == "|" {
            lines.get(i + 1).map(|s| s.trim().to_string()).unwrap_or_default()
        } else {
            v.trim_matches(['\'', '"']).to_string()
        }
    };

    let mut f = FeedInfo::default();
    for (i, line) in lines.iter().enumerate() {
        let l = line.trim();
        if let Some(v) = l.strip_prefix("version:") {
            f.version = val_at(i, v);
        } else if let Some(v) = l.strip_prefix("releaseDate:") {
            f.date = val_at(i, v).chars().take(10).collect();
        } else if let Some(v) = l.strip_prefix("path:") {
            f.path = val_at(i, v);
        } else if let Some(v) = l.strip_prefix("sha512:") {
            if f.sha512_b64.is_empty() {
                f.sha512_b64 = val_at(i, v);
            }
        } else if let Some(v) = l.strip_prefix("size:") {
            if f.size == 0 {
                f.size = v.trim().trim_matches(['\'', '"']).parse().unwrap_or(0);
            }
        }
    }
    f
}

pub async fn check(client: &reqwest::Client, def: SourceDef, gh_token: &str) -> CheckOutcome {
    match def {
        SourceDef::Github { repo } => {
            let url = format!("https://api.github.com/repos/{repo}/releases/latest");
            let mut req = client.get(&url).header("Accept", "application/vnd.github+json");
            let tok = gh_token.trim();
            if !tok.is_empty() {
                // 设置里填了 GitHub Token 就带上（额度 60 → 5000 次/小时）；只发给 api.github.com
                req = req.header("Authorization", format!("Bearer {tok}"));
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => return CheckOutcome { error: net_err(&e), ..Default::default() },
            };

            if !resp.status().is_success() {
                let code = resp.status().as_u16();
                let msg = match code {
                    404 => "404（仓库或 Release 不存在）".to_string(),
                    403 => "403（GitHub 限流了，过会儿再试）".to_string(),
                    _ => format!("HTTP {code}"),
                };
                return CheckOutcome { error: msg, ..Default::default() };
            }

            let rel: GhRelease = match resp.json().await {
                Ok(r) => r,
                Err(e) => return CheckOutcome { error: format!("返回解析失败：{e}"), ..Default::default() },
            };

            let latest = rel.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
            let date: String = rel.published_at.chars().take(10).collect();
            let assets: Vec<AssetInfo> = rel
                .assets
                .iter()
                .filter(|a| !a.name.is_empty())
                .map(|a| AssetInfo {
                    name: a.name.clone(),
                    size: a.size,
                    url: a.browser_download_url.clone(),
                    digest: a.digest.clone().unwrap_or_default(),
                })
                .collect();

            CheckOutcome {
                latest,
                date,
                assets,
                page_url: rel.html_url,
                error: String::new(),
            }
        }

        SourceDef::ElectronFeed { url } => {
            let resp = match client.get(&url).send().await {
                Ok(r) => r,
                Err(e) => return CheckOutcome { error: net_err(&e), ..Default::default() },
            };
            if !resp.status().is_success() {
                return CheckOutcome {
                    error: format!("HTTP {}", resp.status().as_u16()),
                    ..Default::default()
                };
            }
            let text = resp.text().await.unwrap_or_default();
            let info = parse_feed(&text);

            if info.version.is_empty() {
                return CheckOutcome {
                    error: "清单里没有 version 字段".to_string(),
                    ..Default::default()
                };
            }

            // 附件（path）+ 校验摘要（sha512，electron-builder 给的是 base64）
            let mut assets = Vec::new();
            if !info.path.is_empty() {
                let (name, dl) = if info.path.starts_with("http://") || info.path.starts_with("https://") {
                    let n = info
                        .path
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .split('?')
                        .next()
                        .unwrap_or("")
                        .to_string();
                    (n, info.path.clone())
                } else {
                    // 相对文件名：拼到清单所在目录下
                    let base = url.rsplit_once('/').map(|(b, _)| b).unwrap_or("");
                    (info.path.clone(), format!("{base}/{}", info.path.trim_start_matches('/')))
                };
                let digest = if info.sha512_b64.is_empty() {
                    String::new()
                } else {
                    match crate::verify::base64_to_hex(&info.sha512_b64) {
                        Some(h) => format!("sha512:{h}"),
                        None => String::new(),
                    }
                };
                assets.push(AssetInfo {
                    name,
                    size: info.size,
                    url: dl,
                    digest,
                });
            }

            CheckOutcome {
                latest: info.version.trim_start_matches(['v', 'V']).to_string(),
                date: info.date,
                assets,
                page_url: url.clone(),
                error: String::new(),
            }
        }

        SourceDef::Page { url, pattern } => check_page(client, &url, pattern.as_deref()).await,

        SourceDef::WingetHint { .. } => CheckOutcome::default(),
        SourceDef::Web { url } => CheckOutcome { page_url: url, ..Default::default() },
        SourceDef::Exe { url } => check_exe_installer(&url).await,
    }
}

/// 针对 `exe` 类型：把安装包下回来、读它版本资源里的 ProductVersion 当最新版
async fn check_exe_installer(url: &str) -> CheckOutcome {
    // 安装包少说十几 MB，用单独的长超时 client（scan 里那个只有 12 秒）
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .user_agent(concat!("nudge/", env!("CARGO_PKG_VERSION")))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return CheckOutcome {
                error: format!("建下载连接失败：{e}"),
                ..Default::default()
            }
        }
    };

    let resp = match client.get(url).send().await {
        Ok(r) => r,
        Err(e) => {
            return CheckOutcome {
                error: net_err(&e),
                page_url: url.to_string(),
                ..Default::default()
            }
        }
    };
    if !resp.status().is_success() {
        return CheckOutcome {
            error: format!("HTTP {}", resp.status().as_u16()),
            page_url: url.to_string(),
            ..Default::default()
        };
    }

    let final_url = resp.url().to_string();
    let bytes = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => {
            return CheckOutcome {
                error: net_err(&e),
                page_url: url.to_string(),
                ..Default::default()
            }
        }
    };

    let tmp = std::env::temp_dir().join(format!("nudge_vercheck_{}.exe", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, &bytes) {
        return CheckOutcome {
            error: format!("写临时文件失败：{e}"),
            page_url: url.to_string(),
            ..Default::default()
        };
    }
    let ver = exe_product_version(&tmp);
    let _ = std::fs::remove_file(&tmp);

    let Some(latest) = ver else {
        return CheckOutcome {
            error: "安装包里没读到版本信息（不是 exe 或没有 ProductVersion）".to_string(),
            page_url: url.to_string(),
            ..Default::default()
        };
    };

    // 安装包本身就是「附件」：详情抽屉里可以直接点下载
    let fname = file_name_from_url(&final_url).unwrap_or_else(|| "setup.exe".to_string());
    CheckOutcome {
        latest,
        date: String::new(),
        assets: vec![AssetInfo {
            name: fname,
            size: bytes.len() as u64,
            url: url.to_string(),
            digest: String::new(),
        }],
        page_url: url.to_string(),
        error: String::new(),
    }
}

/// URL 路径最后一段的文件名（%XX 解码）；不像文件名就 None
fn file_name_from_url(url: &str) -> Option<String> {
    let path = url.split('?').next().unwrap_or(url).trim_end_matches('/');
    let last = path.rsplit('/').next().unwrap_or("");
    if last.is_empty() || !last.contains('.') {
        return None;
    }
    Some(pct_decode(last))
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 读 exe 的版本资源：优先 ProductVersion，没有就退回 FileVersion
#[cfg(windows)]
fn exe_product_version(path: &std::path::Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle);
        if size == 0 {
            return None;
        }
        // 用 u64 数组当缓冲区，保证对齐
        let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8)];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr() as *mut core::ffi::c_void) == 0 {
            return None;
        }
        let block = buf.as_ptr() as *const core::ffi::c_void;

        // 先拿翻译表（语言 ID + 代码页），才知道 StringFileInfo 该拼哪个语言
        let trans_key: Vec<u16> = "\\VarFileInfo\\Translation"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut trans_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut trans_len: u32 = 0;
        if VerQueryValueW(block, trans_key.as_ptr(), &mut trans_ptr, &mut trans_len) == 0
            || trans_len < 4
            || trans_ptr.is_null()
        {
            return None;
        }
        let t = trans_ptr as *const u16;
        let lang = *t;
        let cp = *t.add(1);

        for field in ["ProductVersion", "FileVersion"] {
            let key = format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\{field}");
            let key_w: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
            let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut len: u32 = 0;
            if VerQueryValueW(block, key_w.as_ptr(), &mut p, &mut len) == 0 || p.is_null() || len == 0 {
                continue;
            }
            let units = (len as usize) / 2;
            let slice = std::slice::from_raw_parts(p as *const u16, units);
            let s = String::from_utf16_lossy(slice);
            let v = s.trim_matches('\0').trim().to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
        None
    }
}

#[cfg(not(windows))]
fn exe_product_version(_path: &std::path::Path) -> Option<String> {
    None
}

/// 针对 `page` 类型：抓网页 / 跟下载跳转，从内容里读出版本号
async fn check_page(client: &reqwest::Client, url: &str, pattern: Option<&str>) -> CheckOutcome {
    let resp = match client.get(url).send().await {
        Ok(r) => r,
        Err(e) => {
            return CheckOutcome {
                error: net_err(&e),
                page_url: url.to_string(),
                ..Default::default()
            }
        }
    };
    if !resp.status().is_success() {
        return CheckOutcome {
            error: format!("HTTP {}", resp.status().as_u16()),
            page_url: url.to_string(),
            ..Default::default()
        };
    }

    let final_url = resp.url().to_string();
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    let size = resp.content_length().unwrap_or(0);

    let mut page_text = String::new();
    let mut assets: Vec<AssetInfo> = Vec::new();

    // 网页 / 文本 / JSON 接口都当「文本」读；像 .exe 这种二进制就只看最终地址
    let is_text = ctype.is_empty()
        || ctype.contains("html")
        || ctype.contains("text")
        || ctype.contains("json")
        || ctype.contains("xml")
        || ctype.contains("javascript");

    if is_text {
        page_text = resp.text().await.unwrap_or_default();
        // 超大页面截一刀，别把内存吃爆（注意别切在半个汉字上）
        if page_text.len() > 2_000_000 {
            let mut n = 2_000_000;
            while n > 0 && !page_text.is_char_boundary(n) {
                n -= 1;
            }
            page_text.truncate(n);
        }
    } else {
        // 不是网页（典型：302 到一个 .exe 安装包）——不读内容，只认最终地址
        let fname = final_url
            .rsplit('/')
            .next()
            .unwrap_or("")
            .split('?')
            .next()
            .unwrap_or("")
            .to_string();
        if !fname.is_empty() {
            assets.push(AssetInfo {
                name: fname,
                size,
                url: final_url.clone(),
                digest: String::new(),
            });
        }
    }

    let mut latest = extract_version(&page_text, pattern).unwrap_or_default();
    if latest.is_empty() {
        latest = extract_version(&final_url, pattern).unwrap_or_default();
    }
    if latest.is_empty() {
        return CheckOutcome {
            error: "页面里没读到版本号".to_string(),
            page_url: url.to_string(),
            ..Default::default()
        };
    }

    CheckOutcome {
        latest,
        date: String::new(),
        assets,
        page_url: url.to_string(),
        error: String::new(),
    }
}

/// 从文本里抽版本号。给了 pattern 就用它（第 1 个捕获组，没有就第 0 组）；
/// 没给就按内置规则：① `Version 5.5.1.104` / `Version: v1.2.3` ② 第一个 x.y.z
fn extract_version(text: &str, pattern: Option<&str>) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if let Some(p) = pattern {
        if let Ok(re) = regex::Regex::new(p) {
            if let Some(c) = re.captures(text) {
                if let Some(m) = c.get(1).or_else(|| c.get(0)) {
                    return Some(m.as_str().to_string());
                }
            }
        }
        return None;
    }

    let re1 = regex::Regex::new(r"(?i)version[\s:：]*v?(\d+(?:\.\d+){1,4})").unwrap();
    if let Some(c) = re1.captures(text) {
        return Some(c[1].to_string());
    }
    let re2 = regex::Regex::new(r"(\d+\.\d+\.\d+(?:\.\d+)?)").unwrap();
    re2.captures(text).map(|c| c[1].to_string())
}

fn net_err(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "连接超时".to_string()
    } else if e.is_connect() {
        "连不上".to_string()
    } else {
        e.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_version_from_page_text() {
        // 荣耀超级工作台官网页面里的原文
        assert_eq!(
            extract_version("... Version 5.5.1.104(SP2) | 2026.12 ...", None).as_deref(),
            Some("5.5.1.104")
        );
        assert_eq!(
            extract_version("Version 20.0.0.23(SP1) | 2026.12", None).as_deref(),
            Some("20.0.0.23")
        );
        // 火绒跳转后的安装包文件名
        assert_eq!(
            extract_version("sysdiag-all-x64-6.0.13.5-2026.12.22.1.exe", None).as_deref(),
            Some("6.0.13.5")
        );
        // 自定义 pattern（VS 发行说明页）
        assert_eq!(
            extract_version("<h1>Visual Studio 2026</h1><p>18.13.2</p>", Some(r"18\.\d+\.\d+"))
                .as_deref(),
            Some("18.13.2")
        );
    }

    #[test]
    fn parses_electron_feed_with_sha512() {
        // DeepSeek Harness 的 stable.yml 真实内容（节选）：有 `>-` 折叠写法 + sha512
        let text = r#"version: 0.3.0-rc.4
files:
  - url: >-
      https://download.deepseek.com/dsh-desk/bin/win-x64/stable/deepseek-harness-0.3.0-rc.4-win-x64.exe
    size: 312770288
    sha512: >-
      v17xQYa8xEJT+McY7D4PJmrMO/Rz+R2h447gAtECY1OVO8AWh10tzFqEKc9I43Xhi7uU5r9MXpazyGZEAhls2A==
path: >-
  https://download.deepseek.com/dsh-desk/bin/win-x64/stable/deepseek-harness-0.3.0-rc.4-win-x64.exe
sha512: >-
  v17xQYa8xEJT+McY7D4PJmrMO/Rz+R2h447gAtECY1OVO8AWh10tzFqEKc9I43Xhi7uU5r9MXpazyGZEAhls2A==
stagingPercentage: 100
releaseDate: '2026-12-17T12:00:43.452Z'
"#;
        let f = parse_feed(text);
        assert_eq!(f.version, "0.3.0-rc.4");
        assert_eq!(f.date, "2026-12-17");
        assert_eq!(f.size, 312770288);
        assert!(f.path.starts_with("https://download.deepseek.com/"));
        assert_eq!(crate::verify::base64_to_hex(&f.sha512_b64).unwrap().len(), 128);
    }
}